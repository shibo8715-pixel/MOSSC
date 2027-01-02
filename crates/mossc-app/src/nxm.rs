//! N 网 `nxm://` 协议链接：解析、命令行识别与 Windows 注册表关联。
//!
//! N 网“模组管理器下载（Mod Manager Download）”会调用形如
//! `nxm://skyrimspecialedition/mods/12345/files/67890?key=...&expires=...&user_id=...`
//! 的链接。MOSSC 启动时把当前 exe 注册为 `nxm` 协议处理程序（仅写 HKCU，无需管理员权限），
//! 之后点击 N 网按钮就会启动/唤醒 MOSSC 并进入下载流程。

use std::path::Path;

use crate::model::AppError;

pub const NXM_SCHEME: &str = "nxm://";
pub const SUPPORTED_GAME: &str = "skyrimspecialedition";

/// 解析后的 nxm 下载链接。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NxmLink {
    pub game: String,
    pub mod_id: u64,
    pub file_id: u64,
    pub key: String,
    pub expires: Option<String>,
    pub user_id: Option<String>,
    pub raw: String,
}

impl NxmLink {
    /// N 网模组页面 URL（写入下载元信息，供“来源网页”使用）。
    pub fn mod_page_url(&self) -> String {
        format!(
            "https://www.nexusmods.com/{}/mods/{}",
            self.game, self.mod_id
        )
    }
}

/// 从命令行参数中找出第一个 `nxm://` 链接（大小写不敏感）。
pub fn find_nxm_arg<I, S>(args: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    for arg in args {
        let s = arg.as_ref().trim().trim_matches('"').trim();
        if s.get(..NXM_SCHEME.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(NXM_SCHEME))
        {
            return Some(s.to_owned());
        }
    }
    None
}

/// 解析 nxm:// 链接并校验必要参数。
pub fn parse_nxm_url(input: &str) -> Result<NxmLink, AppError> {
    let raw = input.trim().trim_matches('"').trim();
    if !raw
        .get(..NXM_SCHEME.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(NXM_SCHEME))
    {
        return Err(AppError("这不是有效的 nxm:// 下载链接".into()));
    }
    let rest = &raw[NXM_SCHEME.len()..];
    let (before_frag, _frag) = match rest.split_once('#') {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let (path_query, query) = match before_frag.split_once('?') {
        Some((p, q)) => (p, q),
        None => (before_frag, ""),
    };
    // 去掉可能出现的开头的 /，允许有多余斜杠。
    let path = path_query.trim_matches('/');
    let mut segs = path.split('/').filter(|s| !s.is_empty()).map(percent_decode);
    let game_raw = segs
        .next()
        .ok_or_else(|| AppError("nxm 链接缺少游戏标识".into()))?;
    let game = game_raw.trim().to_ascii_lowercase();
    if game != SUPPORTED_GAME {
        return Err(AppError(format!(
            "仅支持《上古卷轴 5：特别版》（{SUPPORTED_GAME}）的 nxm 链接，实际为“{game_raw}”"
        )));
    }
    let mods_kw = segs.next().unwrap_or_default();
    let mod_id_raw = segs.next().unwrap_or_default();
    let files_kw = segs.next().unwrap_or_default();
    let file_id_raw = segs.next().unwrap_or_default();
    if !mods_kw.eq_ignore_ascii_case("mods") || !files_kw.eq_ignore_ascii_case("files") {
        return Err(AppError(
            "nxm 链接路径格式不正确（应类似 nxm://skyrimspecialedition/mods/模组ID/files/文件ID?key=...）".into(),
        ));
    }
    let mod_id: u64 = mod_id_raw
        .trim()
        .parse()
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(|| AppError(format!("nxm 链接中的模组 ID 无效：“{mod_id_raw}”")))?;
    let file_id: u64 = file_id_raw
        .trim()
        .parse()
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(|| AppError(format!("nxm 链接中的文件 ID 无效：“{file_id_raw}”")))?;

    let mut key = String::new();
    let mut expires = None;
    let mut user_id = None;
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        };
        match k.to_ascii_lowercase().as_str() {
            "key" => key = v,
            "expires" => {
                let t = v.trim().to_owned();
                if !t.is_empty() {
                    expires = Some(t);
                }
            }
            "user_id" => {
                let t = v.trim().to_owned();
                if !t.is_empty() {
                    user_id = Some(t);
                }
            }
            _ => {}
        }
    }
    if key.trim().is_empty() {
        return Err(AppError(
            "nxm 链接缺少 key 参数：请登录 N 网后重新点击“模组管理器下载（Mod Manager Download）”".into(),
        ));
    }
    Ok(NxmLink {
        game,
        mod_id,
        file_id,
        key,
        expires,
        user_id,
        raw: raw.to_owned(),
    })
}

/// 构造 Nexus API 的 download_link 接口地址（带 nxm key/expires 查询参数）。
///
/// 与 N 网下载接口约定保持一致：非会员下载只传 `key` 和 `expires`（`user_id` 仅用于
/// 本地校验链接归属，不放进 API 查询参数）。
pub fn api_download_link_url(link: &NxmLink) -> String {
    let mut u = format!(
        "https://api.nexusmods.com/v1/games/{}/mods/{}/files/{}/download_link.json?key={}",
        link.game,
        link.mod_id,
        link.file_id,
        percent_encode(&link.key)
    );
    if let Some(exp) = &link.expires {
        u.push_str("&expires=");
        u.push_str(&percent_encode(exp));
    }
    u
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 去掉 Windows `canonicalize()` 返回的 `\\?\` 逐字前缀，得到 Shell/注册表可用的普通路径。
///
/// `\\?\D:\...` 这类路径不适合直接写入 `nxm\shell\open\command`，Windows 外壳按普通命令行
/// 解析时可能无法启动程序（表现为点击 N 网“模组管理器下载”毫无反应）。
pub fn shell_friendly_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        s.into_owned()
    }
}

/// 把 `nxm` 协议关联到当前 MOSSC 程序（仅写当前用户 HKCU，无需管理员）。
///
/// 通过 `mossc-vfs` 的 Advapi32 封装直接写注册表（不启动 `reg.exe`，避免控制台窗口闪动）：
/// - `HKCU\Software\Classes\nxm` 默认值 `URL:NXM Protocol`，`URL Protocol` 空值；
/// - `HKCU\Software\Classes\nxm\DefaultIcon` 默认值 `"<exe>",0`；
/// - `HKCU\Software\Classes\nxm\shell\open\command` 默认值 `"<exe>" "%1"`。
pub fn register_nxm_protocol(exe_path: &Path) -> Result<(), AppError> {
    #[cfg(windows)]
    {
        let exe = exe_path
            .canonicalize()
            .unwrap_or_else(|_| exe_path.to_path_buf());
        let exe_str = shell_friendly_path(&exe);
        if exe_str.contains('"') {
            return Err(AppError("程序路径包含非法引号，无法注册 nxm 协议".into()));
        }
        let map_err =
            |e: String| AppError(format!("注册 nxm 协议关联失败：{e}"));
        mossc_vfs::registry::set_hkcu_string_values(
            r"Software\Classes\nxm",
            &[
                (None, "URL:NXM Protocol"),
                (Some("URL Protocol"), ""),
            ],
        )
        .map_err(map_err)?;
        mossc_vfs::registry::set_hkcu_string_values(
            r"Software\Classes\nxm\DefaultIcon",
            &[(None, &format!("\"{exe_str}\",0"))],
        )
        .map_err(map_err)?;
        mossc_vfs::registry::set_hkcu_string_values(
            r"Software\Classes\nxm\shell\open\command",
            &[(None, &format!("\"{exe_str}\" \"%1\""))],
        )
        .map_err(map_err)?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        Err(AppError("nxm:// 协议关联仅支持 Windows".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_nxm_link_and_builds_api_url() {
        let link = parse_nxm_url(
            "nxm://skyrimspecialedition/mods/12345/files/67890?key=AbC%2B1&expires=1799999999&user_id=42",
        )
        .unwrap();
        assert_eq!(link.game, "skyrimspecialedition");
        assert_eq!(link.mod_id, 12345);
        assert_eq!(link.file_id, 67890);
        assert_eq!(link.key, "AbC+1");
        assert_eq!(link.expires.as_deref(), Some("1799999999"));
        assert_eq!(link.user_id.as_deref(), Some("42"));
        assert_eq!(link.mod_page_url(), "https://www.nexusmods.com/skyrimspecialedition/mods/12345");
        let api = api_download_link_url(&link);
        assert!(api.starts_with("https://api.nexusmods.com/v1/games/skyrimspecialedition/mods/12345/files/67890/download_link.json?"));
        assert!(api.contains("key=AbC%2B1"));
        assert!(api.contains("expires=1799999999"));
        assert!(!api.contains("user_id="));
    }

    #[test]
    fn rejects_bad_links() {
        assert!(parse_nxm_url("https://www.nexusmods.com/x").unwrap_err().0.contains("nxm"));
        assert!(parse_nxm_url("nxm://oblivion/mods/1/files/2?key=k").unwrap_err().0.contains("仅支持"));
        assert!(parse_nxm_url("nxm://skyrimspecialedition/mods/abc/files/2?key=k").unwrap_err().0.contains("模组 ID"));
        assert!(parse_nxm_url("nxm://skyrimspecialedition/mods/1/files/0?key=k").unwrap_err().0.contains("文件 ID"));
        assert!(parse_nxm_url("nxm://skyrimspecialedition/mods/1/files/2").unwrap_err().0.contains("key"));
    }

    #[test]
    fn shell_friendly_path_strips_verbatim_prefix() {
        assert_eq!(
            shell_friendly_path(Path::new(r"\\?\D:\Games\Mossc\mossc-ui.exe")),
            r"D:\Games\Mossc\mossc-ui.exe"
        );
        assert_eq!(
            shell_friendly_path(Path::new(r"\\?\UNC\server\share\mossc-ui.exe")),
            r"\\server\share\mossc-ui.exe"
        );
        assert_eq!(
            shell_friendly_path(Path::new(r"D:\Games\Mossc\mossc-ui.exe")),
            r"D:\Games\Mossc\mossc-ui.exe"
        );
    }

    #[test]
    fn finds_nxm_argument_case_insensitively() {
        let args = vec!["mossc-ui.exe".to_string(), "\"NXM://skyrimspecialedition/mods/1/files/2?key=k\"".to_string()];
        let found = find_nxm_arg(args).unwrap();
        assert!(found.starts_with("NXM://"));
        assert!(find_nxm_arg(["mossc-ui.exe", "--flag"]).is_none());
        // 非 ASCII 参数不能因按字节切片而 panic。
        assert!(find_nxm_arg(["😀a中文字符"]).is_none());
        assert!(parse_nxm_url("中文中文中文").is_err());
    }
}