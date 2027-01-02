//! USVFS 运行期 DLL 准备（Parallel USVFS 1.1.0 Portable 预构建）。
//!
//! Parallel USVFS 1.1.0 Portable 预构建的 overwrite 钩子 trampoline 会把
//! 原函数入口前若干字节原样复制到跳板中；当重入保护触发（例如钩子内部再次调用
//! 同一个 API）时会执行这段副本。本机 KERNELBASE 的 `SetFileAttributesW` 前 13
//! 字节包含相对 `call` 与 `jz`，副本在跳板地址执行时会跳到相邻跳板中间，破坏
//! 寄存器和栈，进而导致后续 `CreateDirectoryW` 钩子入口 `movaps` 崩溃（Pandora
//! 启动崩溃的根因）。
//!
//! 这里不修改 `third_party/parallel-usvfs` 的原始预构建，而是在系统临时目录生成一份
//! 打过补丁的运行副本（唯一正常路径，不依赖进程内内存 detour），包含两项兼容修复：
//! 1. 把 `hook_SetFileAttributesW` 的入口改为 `mov eax, 1; ret`，使其成为“成功但不
//!    改写属性”的无害钩子，避免重入 skip 路径破坏栈；
//! 2. 直接改写内嵌 udis86 `clear_insn` 的尾部机器码，使其同时清零四个操作数的
//!    `type` 与 `base` 字段。该修复写在 DLL 文件副本中，因此 USVFS 自动注入的
//!    子进程（例如 SKSE loader → SkyrimSE.exe）也会生效，不再只依赖对顶层进程的
//!    挂起期内存 detour。
//!
//! 其余 USVFS 行为、钩子集合与原始文件保持不变。

use std::path::{Path, PathBuf};

/// 预构建 `usvfs_x64.dll`（Parallel USVFS 1.1.0 Portable）的文件大小。
const PREBUILT_DLL_SIZE: usize = 1_631_232;
/// `usvfs::hook_SetFileAttributesW`（RVA 0xB05C0）在文件中的偏移（`.text` RVA 0x1000 / 文件偏移 0x400）。
const HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET: usize = 0xAF9C0;
/// 该函数原始入口字节（用于确认目标确实是这一份预构建）。
const HOOK_SET_FILE_ATTRIBUTES_W_ORIGINAL: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x18, 0x56, 0x57, 0x41, 0x56, 0x48, 0x81, 0xEC, 0xA0, 0x01, 0x00, 0x00,
];
/// `mov eax, 1; ret`：SetFileAttributesW 钩子直接返回 TRUE。
const HOOK_SET_FILE_ATTRIBUTES_W_PATCH: [u8; 6] = [0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3];

/// 内嵌 udis86 `clear_insn` 尾部（四个操作数清零块）的 RVA。
/// 对应的文件偏移 = RVA - 0xC00（`.text` RVA 0x1000 / 文件偏移 0x400）。
const CLEAR_INSN_TAIL_RVA: u32 = 0xE3FAD;
const CLEAR_INSN_TAIL_FILE_OFFSET: usize = CLEAR_INSN_TAIL_RVA as usize - 0xC00;
const CLEAR_INSN_TAIL_LEN: usize = 100;

/// 原始 `clear_insn` 尾部 4×25 字节：只清零四个操作数的 `type`（+0x188），
/// 遗留的 `base`（+0x190）会在后续 hook 检测中被误读为“已有钩子地址”。
const CLEAR_INSN_TAIL_ORIGINAL: [u8; CLEAR_INSN_TAIL_LEN] = [
    0xB8, 0x30, 0x00, 0x00, 0x00, 0x48, 0x6B, 0xC0, 0x00, 0x48, 0x8B, 0x4C, 0x24, 0x10, 0xC7, 0x84,
    0x01, 0x88, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xB8, 0x30, 0x00, 0x00, 0x00, 0x48, 0x6B,
    0xC0, 0x01, 0x48, 0x8B, 0x4C, 0x24, 0x10, 0xC7, 0x84, 0x01, 0x88, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0xB8, 0x30, 0x00, 0x00, 0x00, 0x48, 0x6B, 0xC0, 0x02, 0x48, 0x8B, 0x4C, 0x24, 0x10,
    0xC7, 0x84, 0x01, 0x88, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xB8, 0x30, 0x00, 0x00, 0x00,
    0x48, 0x6B, 0xC0, 0x03, 0x48, 0x8B, 0x4C, 0x24, 0x10, 0xC7, 0x84, 0x01, 0x88, 0x01, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00,
];

/// 静态修复代码：一次性加载 context，并用 eax=0 清零四个操作数的 type 与 base
/// （0x188/0x190、0x1B8/0x1C0、0x1E8/0x1F0、0x218/0x220），随后以 NOP 填充，
/// 交回原有 `pop rdi; ret`。
const CLEAR_INSN_TAIL_PATCH_CODE: [u8; 55] = [
    0x48, 0x8B, 0x4C, 0x24, 0x10, 0x31, 0xC0, 0x89, 0x81, 0x88, 0x01, 0x00, 0x00, 0x89, 0x81, 0x90,
    0x01, 0x00, 0x00, 0x89, 0x81, 0xB8, 0x01, 0x00, 0x00, 0x89, 0x81, 0xC0, 0x01, 0x00, 0x00, 0x89,
    0x81, 0xE8, 0x01, 0x00, 0x00, 0x89, 0x81, 0xF0, 0x01, 0x00, 0x00, 0x89, 0x81, 0x18, 0x02, 0x00,
    0x00, 0x89, 0x81, 0x20, 0x02, 0x00, 0x00,
];

fn clear_insn_tail_is_patched(tail: &[u8]) -> bool {
    tail.len() == CLEAR_INSN_TAIL_LEN
        && tail[..CLEAR_INSN_TAIL_PATCH_CODE.len()] == CLEAR_INSN_TAIL_PATCH_CODE
        && tail[CLEAR_INSN_TAIL_PATCH_CODE.len()..]
            .iter()
            .all(|&b| b == 0x90)
}

/// 对预构建 DLL 内容打运行期兼容补丁。
///
/// 如果不是已知的那份预构建（大小或任一补丁区域字节不匹配），原样返回 `None`，
/// 由调用方回退到原始路径，避免误改用户自定义或未来版本的 DLL。
fn patch_prebuilt_dll(original: &[u8]) -> Option<Vec<u8>> {
    if original.len() != PREBUILT_DLL_SIZE {
        return None;
    }
    let head = original.get(
        HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET
            ..HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_ORIGINAL.len(),
    )?;
    if head != HOOK_SET_FILE_ATTRIBUTES_W_ORIGINAL {
        return None;
    }
    let tail = original.get(
        CLEAR_INSN_TAIL_FILE_OFFSET..CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN,
    )?;
    if tail != CLEAR_INSN_TAIL_ORIGINAL {
        return None;
    }
    let mut patched = original.to_vec();
    patched[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET
        ..HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_PATCH.len()]
        .copy_from_slice(&HOOK_SET_FILE_ATTRIBUTES_W_PATCH);
    let tail = &mut patched
        [CLEAR_INSN_TAIL_FILE_OFFSET..CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN];
    tail.fill(0x90);
    tail[..CLEAR_INSN_TAIL_PATCH_CODE.len()].copy_from_slice(&CLEAR_INSN_TAIL_PATCH_CODE);
    Some(patched)
}

/// 判断给定 DLL 内容是否已经包含两项静态兼容补丁（测试用）。
#[cfg(test)]
fn is_statically_patched_bytes(data: &[u8]) -> bool {
    if data.len() != PREBUILT_DLL_SIZE {
        return false;
    }
    let hook_ok = data.get(
        HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET
            ..HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_PATCH.len(),
    ) == Some(HOOK_SET_FILE_ATTRIBUTES_W_PATCH.as_slice());
    let tail_ok = data
        .get(CLEAR_INSN_TAIL_FILE_OFFSET..CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN)
        .is_some_and(clear_insn_tail_is_patched);
    hook_ok && tail_ok
}

/// 从文件指定偏移读取一段字节；文件缺失或长度不足时返回 `false`。
fn read_at(path: &Path, offset: usize, buf: &mut [u8]) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    file.seek(SeekFrom::Start(offset as u64)).is_ok()
        && file.read_exact(buf).is_ok()
}

fn file_len(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// 是否为已知的 Parallel USVFS 1.1.0 Portable 预构建原件（只读取文件大小与两处补丁区域）。
fn is_known_prebuilt_file(path: &Path) -> bool {
    if file_len(path) != Some(PREBUILT_DLL_SIZE as u64) {
        return false;
    }
    let mut head = [0u8; 16];
    if !read_at(path, HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET, &mut head)
        || head != HOOK_SET_FILE_ATTRIBUTES_W_ORIGINAL
    {
        return false;
    }
    let mut tail = [0u8; CLEAR_INSN_TAIL_LEN];
    read_at(path, CLEAR_INSN_TAIL_FILE_OFFSET, &mut tail) && tail == CLEAR_INSN_TAIL_ORIGINAL
}

/// 某个已落盘的 USVFS DLL 是否已是打过两项静态补丁的运行副本。
/// 只读取文件大小与两处补丁区域，不把整份 1.6 MiB DLL 读入内存。
pub(super) fn has_static_patches(path: &Path) -> bool {
    if file_len(path) != Some(PREBUILT_DLL_SIZE as u64) {
        return false;
    }
    let mut hook = [0u8; 6];
    if !read_at(path, HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET, &mut hook)
        || hook != HOOK_SET_FILE_ATTRIBUTES_W_PATCH
    {
        return false;
    }
    let mut tail = [0u8; CLEAR_INSN_TAIL_LEN];
    read_at(path, CLEAR_INSN_TAIL_FILE_OFFSET, &mut tail) && clear_insn_tail_is_patched(&tail)
}

/// 与 `usvfs_x64.dll` 同目录运行所必需的 x86 DLL 与两个代理程序。
///
/// USVFS 启动 32 位目标（或 64 位父进程拉起 32 位子进程）时，会在
/// `usvfs_x64.dll` 同目录查找 `usvfs_proxy_x64.exe` / `usvfs_proxy_x86.exe`
/// 与 `usvfs_x86.dll`。运行期 DLL 复制到临时目录时必须把这些配套文件一并
/// 复制过去，否则 SSEEdit / BethINI 等 32 位工具会因“proxy not found”无法启动。
const RUNTIME_COMPANION_FILES: [&str; 3] = [
    "usvfs_x86.dll",
    "usvfs_proxy_x64.exe",
    "usvfs_proxy_x86.exe",
];

fn stage_runtime_companions(source_dir: &Path, dest_dir: &Path) {
    if std::fs::create_dir_all(dest_dir).is_err() {
        return;
    }
    for name in RUNTIME_COMPANION_FILES {
        let src = source_dir.join(name);
        let Ok(data) = std::fs::read(&src) else {
            continue;
        };
        let dst = dest_dir.join(name);
        if let Ok(existing) = std::fs::read(&dst) {
            if existing == data {
                continue;
            }
        }
        let tmp = dest_dir.join(format!("{name}.tmp.{}", std::process::id()));
        if std::fs::write(&tmp, &data).is_err() {
            let _ = std::fs::remove_file(&tmp);
            continue;
        }
        if std::fs::rename(&tmp, &dst).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn runtime_copy_path() -> PathBuf {
    std::env::temp_dir()
        .join("MOSSC")
        .join("usvfs-runtime")
        .join("v1.1.0-portable")
        .join("usvfs_x64.dll")
}

/// 为给定原始 DLL 返回实际应加载的运行期 DLL 路径。
///
/// 能识别并打补丁时返回临时目录中的补丁副本；否则原样返回 `original`。
/// 补丁副本写入是原子的（先写临时文件再重命名），并被多个管理器和子进程共享读取。
pub fn runtime_dll_for(original: &Path) -> PathBuf {
    // 先以轻量读取确认来源是已知预构建：非已知版本原样返回，避免误用临时目录中的旧副本。
    if !is_known_prebuilt_file(original) {
        return original.to_path_buf();
    }
    let dest = runtime_copy_path();
    let Some(dir) = dest.parent() else {
        return original.to_path_buf();
    };
    let source_dir = original.parent().unwrap_or_else(|| Path::new("."));
    if has_static_patches(&dest) {
        stage_runtime_companions(source_dir, dir);
        return dest;
    }
    let Ok(data) = std::fs::read(original) else {
        return original.to_path_buf();
    };
    let Some(patched) = patch_prebuilt_dll(&data) else {
        return original.to_path_buf();
    };
    if std::fs::create_dir_all(dir).is_err() {
        return original.to_path_buf();
    }
    let tmp = dir.join(format!("usvfs_x64.dll.tmp.{}", std::process::id()));
    if std::fs::write(&tmp, &patched).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return original.to_path_buf();
    }
    if std::fs::rename(&tmp, &dest).is_err() {
        let _ = std::fs::remove_file(&tmp);
        if has_static_patches(&dest) {
            stage_runtime_companions(source_dir, dir);
            return dest;
        }
        return original.to_path_buf();
    }
    stage_runtime_companions(source_dir, dir);
    dest
}

/// 使用默认 USVFS DLL 解析出的运行期 DLL 路径（供诊断信息展示）。
pub fn runtime_default_dll_path() -> PathBuf {
    runtime_dll_for(&crate::worker::default_dll_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_prebuilt() -> Vec<u8> {
        let mut fake = vec![0u8; PREBUILT_DLL_SIZE];
        fake[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET
            ..HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_ORIGINAL.len()]
            .copy_from_slice(&HOOK_SET_FILE_ATTRIBUTES_W_ORIGINAL);
        fake[CLEAR_INSN_TAIL_FILE_OFFSET
            ..CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN]
            .copy_from_slice(&CLEAR_INSN_TAIL_ORIGINAL);
        fake
    }

    #[test]
    fn patches_known_prebuilt_at_both_regions() {
        let fake = fake_prebuilt();
        let patched = patch_prebuilt_dll(&fake).expect("should patch known prebuilt layout");
        assert_eq!(patched.len(), fake.len());
        assert_eq!(
            &patched[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET
                ..HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_PATCH.len()],
            &HOOK_SET_FILE_ATTRIBUTES_W_PATCH
        );
        assert_eq!(
            &patched[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET - 1],
            &fake[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET - 1]
        );
        assert_eq!(
            &patched[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_PATCH.len()],
            &fake[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET + HOOK_SET_FILE_ATTRIBUTES_W_PATCH.len()]
        );
        let tail = &patched
            [CLEAR_INSN_TAIL_FILE_OFFSET..CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN];
        assert!(clear_insn_tail_is_patched(tail));
        assert_eq!(
            &patched[CLEAR_INSN_TAIL_FILE_OFFSET - 1],
            &fake[CLEAR_INSN_TAIL_FILE_OFFSET - 1]
        );
        assert_eq!(
            &patched[CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN],
            &fake[CLEAR_INSN_TAIL_FILE_OFFSET + CLEAR_INSN_TAIL_LEN]
        );
        assert!(!is_statically_patched_bytes(&fake));
        assert!(is_statically_patched_bytes(&patched));
    }

    #[test]
    fn bundled_parallel_prebuilt_matches_known_layout() {
        let path = crate::worker::default_dll_path();
        let data = std::fs::read(&path).expect("应能读取 Parallel USVFS 预构建原始 DLL");
        let patched =
            patch_prebuilt_dll(&data).expect("Parallel USVFS 1.1.0 Portable 预构建应匹配已知布局");
        assert!(is_statically_patched_bytes(&patched));
    }

    #[test]
    fn unknown_or_wrong_size_dll_is_left_untouched() {
        assert!(patch_prebuilt_dll(&[0u8; 32]).is_none());
        let mut wrong_hook = fake_prebuilt();
        wrong_hook[HOOK_SET_FILE_ATTRIBUTES_W_FILE_OFFSET] = 0xCC;
        assert!(patch_prebuilt_dll(&wrong_hook).is_none());
        let mut wrong_tail = fake_prebuilt();
        let tail_byte = CLEAR_INSN_TAIL_FILE_OFFSET + 3;
        wrong_tail[tail_byte] ^= 0xFF;
        assert!(patch_prebuilt_dll(&wrong_tail).is_none());
    }

    #[test]
    fn static_patch_file_check_reads_only_patch_regions() {
        let base = std::env::temp_dir().join(format!(
            "mossc-static-patch-check-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let patched = patch_prebuilt_dll(&fake_prebuilt()).unwrap();
        std::fs::write(&base, &patched).unwrap();
        assert!(has_static_patches(&base));

        let raw = base.with_extension("raw");
        std::fs::write(&raw, fake_prebuilt()).unwrap();
        assert!(!has_static_patches(&raw));

        assert!(!has_static_patches(&base.with_extension("missing")));
        let _ = std::fs::remove_file(&base);
        let _ = std::fs::remove_file(&raw);
    }

    #[test]
    fn missing_dll_falls_back_to_original_path() {
        let missing = Path::new(r"Z:\mossc-no-such-dir\usvfs_x64.dll");
        assert_eq!(runtime_dll_for(missing), missing.to_path_buf());
    }

    #[test]
    fn runtime_companions_are_staged_and_refreshed() {
        let base = std::env::temp_dir().join(format!(
            "mossc-runtime-companions-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        for name in RUNTIME_COMPANION_FILES {
            std::fs::write(src.join(name), format!("payload-{name}")).unwrap();
        }
        stage_runtime_companions(&src, &dst);
        for name in RUNTIME_COMPANION_FILES {
            assert_eq!(
                std::fs::read(dst.join(name)).unwrap(),
                format!("payload-{name}").as_bytes()
            );
        }
        std::fs::write(src.join("usvfs_proxy_x86.exe"), b"updated").unwrap();
        stage_runtime_companions(&src, &dst);
        assert_eq!(
            std::fs::read(dst.join("usvfs_proxy_x86.exe")).unwrap(),
            b"updated"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}