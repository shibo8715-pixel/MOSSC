//! install 相关服务层测试。

use super::*;

#[test]
fn install_plain_zip_previews_cancels_and_installs() {
    let f = Fixture::new();
    write_file(
        &f.root.join("downloads/MyPack.zip"),
        &make_zip(&[
            ("Data/Textures/added.dds", b"texture"),
            ("readme.txt", b"hello"),
            ("fomod/ignored.txt", b"x"),
        ]),
    );
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::Refresh);
    svc.remember_download_source(
        "MyPack.zip",
        DownloadMeta {
            url: Some("https://www.nexusmods.com/skyrimspecialedition/mods/456".into()),
            mod_id: Some("456".into()),
            mod_name: Some("My Pack".into()),
            author: Some("Author".into()),
            version: None,
        },
    );

    let events = svc.handle_command(AppCommand::PreviewInstall("MyPack.zip".into()));
    assert!(events.iter().any(|e| matches!(e, AppEvent::StateUpdated(s) if s.background_jobs == 1)));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回安装预览");
    assert_eq!(preview.install_name, "MyPack");
    assert!(!preview.is_fomod);
    assert!(!f.root.join("Mod/mods/MyPack").exists(), "预览不得写入模组目录");
    // 解压工作目录位于数据根 downloads/ 内的隐藏目录，不使用系统临时区。
    assert!(!f.root.join("install_tmp").exists());
    let work_dir = fs::read_dir(f.root.join("downloads"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with(".mossc-install-"))
                .unwrap_or(false)
        })
        .expect("应在安装包所在 downloads 目录内创建工作目录");
    assert_eq!(work_dir.parent(), Some(f.root.join("downloads").as_path()));
    assert!(work_dir.is_dir());

    let _ = svc.handle_command(AppCommand::CancelInstall);
    assert!(!f.root.join("Mod/mods/MyPack").exists());
    wait_until(|| !work_dir.exists());
    assert!(!work_dir.exists(), "取消后应在后台清理安装包旁工作目录");
    assert!(!f.root.join("install_tmp").exists(), "取消后数据根不应残留 staging");

    let _ = svc.handle_command(AppCommand::PreviewInstall("MyPack.zip".into()));
    let _ = wait_background(&mut svc);
    let events = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::New, name: None });
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("正在后台安装"))));
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallFinished { .. })));
    let installed = f.root.join("Mod/mods/MyPack");
    assert!(installed.join("Textures/added.dds").is_file(), "应剥离顶层 Data/");
    assert!(installed.join("readme.txt").is_file());
    assert!(!installed.join("fomod").exists());
    let meta = fs::read_to_string(installed.join("meta.ini")).unwrap();
    assert!(meta.contains("installationFile=MyPack.zip"));
    assert!(meta.contains("modid=456"), "安装时应把内存来源写入模组自身 meta.ini");
    assert!(meta.contains("url=https://www.nexusmods.com/skyrimspecialedition/mods/456"));
    assert!(!f.root.join("cache/download_meta.ini").exists(), "不应再生成独立来源缓存");
    let modlist = fs::read_to_string(f.uk().join("modlist.txt")).unwrap();
    assert!(modlist.contains("+MyPack"));
    assert!(svc.state().mods.iter().any(|m| m.name == "MyPack" && m.active));
    wait_until(|| {
        let leftovers = fs::read_dir(f.root.join("downloads"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| e.file_name().to_string_lossy().starts_with(".mossc-"))
                    .count()
            })
            .unwrap_or(0);
        leftovers == 0
    });
    let leftovers = fs::read_dir(f.root.join("downloads"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with(".mossc-"))
                .count()
        })
        .unwrap_or(0);
    assert_eq!(leftovers, 0, "安装完成后应在后台清理安装包旁工作目录");
}

#[test]
fn install_archive_detects_renamed_installed_mod_after_restart() {
    let f = Fixture::new();
    write_file(
        &f.root.join("downloads/OpenShaders-2.29.0.zip"),
        &make_zip(&[("Data/SKSE/Plugins/open_shaders.dll", b"bin")]),
    );
    let mut svc = f.open();
    svc.remember_download_source(
        "OpenShaders-2.29.0.zip",
        DownloadMeta {
            url: Some("https://www.nexusmods.com/skyrimspecialedition/mods/180419".into()),
            mod_id: Some("180419".into()),
            mod_name: Some("Open Shaders".into()),
            author: None,
            version: Some("2.29.0".into()),
        },
    );
    let _ = svc.handle_command(AppCommand::PreviewInstall("OpenShaders-2.29.0.zip".into()));
    let _ = wait_background(&mut svc);
    let _ = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::New, name: None });
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallFinished { .. })));
    let installed_dir = f.root.join("Mod/mods/OpenShaders-2.29.0");
    assert!(installed_dir.join("SKSE/Plugins/open_shaders.dll").is_file());

    // 用户把模组改名，然后重启管理器（本次运行期下载来源内存清空）。
    let id = mod_id(svc.state(), "OpenShaders-2.29.0");
    let _ = svc.handle_command(AppCommand::RenameMod {
        id,
        name: "Open Shaders".into(),
    });
    assert!(f.root.join("Mod/mods/Open Shaders").is_dir());
    drop(svc);
    let mut svc = f.open();

    let _ = svc.handle_command(AppCommand::PreviewInstall("OpenShaders-2.29.0.zip".into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("重启后应能生成安装预览");
    assert_eq!(
        preview.conflict_with.as_deref(),
        Some("Open Shaders"),
        "已安装模组改名后仍应按 installationFile / meta 来源识别为同一模组"
    );
    let _ = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::Replace, name: None });
    let events = wait_background(&mut svc);
    let name = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallFinished { name, mode: InstallMode::Replace, .. } => Some(name.clone()),
            _ => None,
        })
        .expect("应按替换方式安装到原模组");
    assert_eq!(name, "Open Shaders");
    let meta = fs::read_to_string(f.root.join("Mod/mods/Open Shaders/meta.ini")).unwrap();
    assert!(meta.contains("installationFile=OpenShaders-2.29.0.zip"), "{meta}");
    assert!(meta.contains("modid=180419"), "重启后应从已安装模组 meta 恢复来源：{meta}");
}

#[test]
fn replace_install_preserves_full_meta_and_updates_version_and_archive() {
    let f = Fixture::new();
    write_file(
        &f.root.join("Mod/mods/HighMod/meta.ini"),
        b"[General]\nmodid=12345\nversion=1.0.0\nnotes=keep notes\ncomments=keep comments\ncustomKey=keep-custom\ninstallationFile=HighMod-1.0.zip\n",
    );
    write_file(
        &f.root.join("downloads/HighMod-2.0.zip"),
        &make_zip(&[("Data/Textures/new.dds", b"new")]),
    );
    let mut svc = f.open();
    svc.remember_download_source(
        "HighMod-2.0.zip",
        DownloadMeta {
            url: Some("https://www.nexusmods.com/skyrimspecialedition/mods/12345".into()),
            mod_id: Some("12345".into()),
            mod_name: Some("HighMod".into()),
            author: None,
            version: Some("2.0.0".into()),
        },
    );
    let _ = svc.handle_command(AppCommand::PreviewInstall("HighMod-2.0.zip".into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回安装预览");
    assert_eq!(preview.conflict_with.as_deref(), Some("HighMod"));
    let _ = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::Replace,
        name: None,
    });
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallFinished { mode: InstallMode::Replace, .. })));
    let installed = f.root.join("Mod/mods/HighMod");
    assert!(installed.join("Textures/new.dds").is_file());
    assert!(!installed.join("HighMod.esp").exists(), "替换应清空旧文件");
    let meta = fs::read_to_string(installed.join("meta.ini")).unwrap();
    assert!(meta.contains("notes=keep notes"), "{meta}");
    assert!(meta.contains("comments=keep comments"), "{meta}");
    assert!(meta.contains("customKey=keep-custom"), "{meta}");
    assert!(meta.contains("modid=12345"), "{meta}");
    assert!(meta.contains("version=2.0.0"), "替换应使用新来源版本：{meta}");
    assert!(meta.contains("installationFile=HighMod-2.0.zip"), "{meta}");
    assert!(!meta.contains("version=1.0.0"), "{meta}");
}

#[test]
fn duplicate_install_detects_by_persisted_nexus_id_after_restart() {
    let f = Fixture::new();
    write_file(
        &f.root.join("Mod/mods/A24-Open Shaders/meta.ini"),
        b"[General]\nmodid=180419\n",
    );
    write_file(&f.root.join("Mod/mods/A24-Open Shaders/open_shaders.dll"), b"bin");
    let archive_name = "Open Shaders 180419 2.29.0 2026-12-22T15-02Z yljvuBi1K.zip";
    write_file(
        &f.root.join("downloads").join(archive_name),
        &make_zip(&[("Data/SKSE/Plugins/open_shaders.dll", b"bin2")]),
    );
    let mut svc = f.open();
    svc.remember_download_source(
        archive_name,
        DownloadMeta {
            url: Some("https://www.nexusmods.com/skyrimspecialedition/mods/180419".into()),
            mod_id: Some("180419".into()),
            mod_name: Some("Open Shaders".into()),
            author: None,
            version: Some("2.29.0".into()),
        },
    );
    drop(svc);
    // 模拟管理器重启：下载项的 N 网来源从 cache/download_sources.ini 恢复。
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall(archive_name.into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回安装预览");
    assert_eq!(
        preview.conflict_with.as_deref(),
        Some("A24-Open Shaders"),
        "应按 N 网 ID 180419 识别改名后的原模组，而不是按模组名或封装包名"
    );
}

#[test]
fn duplicate_install_recovers_missing_legacy_source_from_filename_nexus_id_token() {
    let f = Fixture::new();
    write_file(
        &f.root.join("Mod/mods/A24-Open Shaders/meta.ini"),
        b"[General]\nmodid=180419\n",
    );
    write_file(&f.root.join("Mod/mods/A24-Open Shaders/open_shaders.dll"), b"bin");
    let archive_name = "Open Shaders 180419 2.29.0 2026-12-22T15-02Z yljvuBi1K.zip";
    write_file(
        &f.root.join("downloads").join(archive_name),
        &make_zip(&[("Data/SKSE/Plugins/open_shaders.dll", b"bin2")]),
    );
    // 旧版本下载没有持久化来源：仅凭文件名中的 “180419” 与已安装模组 meta.ini 的 N 网 ID 精确匹配恢复。
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall(archive_name.into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回安装预览");
    assert_eq!(preview.conflict_with.as_deref(), Some("A24-Open Shaders"));
    assert!(
        f.root.join("cache/download_sources.ini").is_file(),
        "恢复出的 N 网来源应写回持久化记录"
    );
}

#[test]
fn install_custom_name_validates_and_lands_just_before_overwrite() {
    let f = Fixture::new();
    write_file(
        &f.root.join("downloads/Pack.zip"),
        &make_zip(&[("Data/Textures/a.dds", b"tex")]),
    );
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall("Pack.zip".into()));
    let _ = wait_background(&mut svc);
    // 空名与保留名拒绝，且不产生安装任务。
    let err = error_text(&svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: Some("   ".into()),
    }));
    assert!(err.contains("不能为空"), "{err}");
    let err = error_text(&svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: Some("Overwrite".into()),
    }));
    assert!(err.contains("保留名"), "{err}");
    // 自定义名称（含非法字符自动替换）成功后：目录使用自定义名，列表最后一位、Overwrite 之前。
    let _ = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: Some("我的材质包".into()),
    });
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallFinished { name, .. } if name == "我的材质包")));
    assert!(f.root.join("Mod/mods/我的材质包/Textures/a.dds").is_file());
    let mods = &svc.state().mods;
    assert_eq!(mods.last().map(|m| m.name.as_str()), Some("Overwrite"));
    assert_eq!(mods[mods.len() - 2].name, "我的材质包");
    assert_eq!(mods[mods.len() - 1].priority, -1);
    assert!(mods[mods.len() - 2].priority > mods[mods.len() - 3].priority);
}

#[test]
fn install_name_typing_existing_mod_prompts_conflict_and_allows_replace() {
    let f = Fixture::new();
    write_file(
        &f.root.join("downloads/Pack.zip"),
        &make_zip(&[("Data/Textures/a.dds", b"tex")]),
    );
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall("Pack.zip".into()));
    let _ = wait_background(&mut svc);
    let _ = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: Some("SameMod".into()),
    });
    let events = wait_background(&mut svc);
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::InstallFinished { name, .. } if name == "SameMod")));

    // 再次安装，在命名弹窗里输入已有模组名（大小写不同）：必须返回冲突事件而不是静默新增 -2。
    let _ = svc.handle_command(AppCommand::PreviewInstall("Pack.zip".into()));
    let _ = wait_background(&mut svc);
    let events = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: Some("samemod".into()),
    });
    assert!(events.iter().any(|e| matches!(
        e,
        AppEvent::InstallNameConflict { existing } if existing == "SameMod"
    )));
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::Status(m) if m.contains("请选择替换、覆盖或新增"))));
    assert!(!f.root.join("Mod/mods/SameMod-2").exists());
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AppEvent::StateUpdated(s) if s.background_jobs > 0)),
        "冲突弹窗出现前不得启动安装后台任务"
    );

    // 冲突弹窗选择“替换”后应写入原同名模组目录，而不是生成新目录。
    let events = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::Replace,
        name: None,
    });
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::Status(m) if m.contains("正在后台安装"))));
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(
        e,
        AppEvent::InstallFinished {
            name,
            mode: InstallMode::Replace,
            ..
        } if name == "SameMod"
    )));
    assert!(!f.root.join("Mod/mods/SameMod-2").exists());
}

#[test]
fn install_fomod_preview_switches_options_and_installs_selected() {
    let f = Fixture::new();
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ModuleConfig>
  <moduleName>Fomod Test</moduleName>
  <requiredInstallFiles><file source="core.esp" destination=""/></requiredInstallFiles>
  <installSteps>
<installStep name="Main">
  <groups>
    <group name="Texture" type="SelectExactlyOne">
      <plugins>
        <plugin name="1K">
          <typeDescriptor><type name="Optional"/></typeDescriptor>
          <files><folder source="1k" destination="textures"/></files>
        </plugin>
        <plugin name="2K">
          <typeDescriptor><type name="Recommended"/></typeDescriptor>
          <conditionFlags><flag name="res">2k</flag></conditionFlags>
          <files><folder source="2k" destination="textures"/></files>
        </plugin>
      </plugins>
    </group>
  </groups>
</installStep>
  </installSteps>
  <conditionalFileInstalls>
<patterns><pattern>
  <patternDependencies><flagDependency flag="res" value="2k"/></patternDependencies>
  <files><file source="extra.esp" destination=""/></files>
</pattern></patterns>
  </conditionalFileInstalls>
</ModuleConfig>"#;
    write_file(
        &f.root.join("downloads/FomodPack.zip"),
        &make_zip(&[
            ("fomod/ModuleConfig.xml", xml.as_bytes()),
            ("core.esp", b"core"),
            ("1k/a.dds", b"one"),
            ("2k/a.dds", b"two"),
            ("extra.esp", b"extra"),
        ]),
    );
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall("FomodPack.zip".into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回 FOMOD 预览");
    assert!(preview.is_fomod);
    assert_eq!(preview.module_name, "Fomod Test");
    assert!(preview.steps[0].groups[0].options[1].selected);
    assert!(!preview.steps[0].groups[0].options[0].selected);

    // 切换到 1K：单选互斥，2K 取消，条件文件 extra.esp 不再安装。
    let events = svc.handle_command(AppCommand::ToggleInstallOption {
        step: 0,
        group: 0,
        plugin: 0,
    });
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    assert!(preview.steps[0].groups[0].options[0].selected);
    assert!(!preview.steps[0].groups[0].options[1].selected);
    let _ = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::New, name: None });
    let _ = wait_background(&mut svc);
    let installed = f.root.join("Mod/mods/FomodPack");
    assert!(installed.join("core.esp").is_file());
    assert_eq!(fs::read(installed.join("textures/a.dds")).unwrap(), b"one");
    assert!(!installed.join("extra.esp").exists());
    assert!(fs::read_to_string(installed.join("meta.ini"))
        .unwrap()
        .contains("installationFile=FomodPack.zip"));
}

#[test]
fn install_sevenz_plain_and_fomod_use_native_extraction() {
    let f = Fixture::new();
    write_7z_fixture(
        &f.root.join("downloads/Plain7z.7z"),
        &[
            ("Data/Textures/a.dds", b"tex"),
            ("readme.txt", b"readme"),
            ("fomod/ignored.txt", b"ignored"),
        ],
    );
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ModuleConfig>
  <moduleName>7z Fomod</moduleName>
  <requiredInstallFiles><folder source="Core" destination="."/></requiredInstallFiles>
  <installSteps>
<installStep name="Main">
  <groups>
    <group name="Patch" type="SelectAny">
      <plugins>
        <plugin name="Extra Patch">
          <typeDescriptor><type name="Optional"/></typeDescriptor>
          <files><folder source="Extra" destination="."/></files>
        </plugin>
      </plugins>
    </group>
  </groups>
</installStep>
  </installSteps>
</ModuleConfig>"#;
    write_7z_fixture(
        &f.root.join("downloads/Fomod7z.7z"),
        &[
            ("fomod/ModuleConfig.xml", xml.as_bytes()),
            ("Core/plugin.esp", b"core"),
            ("Core/Sub/data.bin", b"nested"),
            ("Extra/patch.esp", b"patch"),
            ("Unused/no.esp", b"unused"),
        ],
    );
    let mut svc = f.open();

    // 普通 7z：原生列表 + 原生解压，仍按既有规则剥离 Data/、跳过 fomod/。
    let _ = svc.handle_command(AppCommand::PreviewInstall("Plain7z.7z".into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回普通 7z 预览");
    assert!(!preview.is_fomod);
    let _ = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: None,
    });
    let _ = wait_background(&mut svc);
    let installed = f.root.join("Mod/mods/Plain7z");
    assert_eq!(fs::read(installed.join("Textures/a.dds")).unwrap(), b"tex");
    assert!(installed.join("readme.txt").is_file());
    assert!(!installed.join("fomod").exists());

    // 含 FOMOD 的 7z：预览原生取配置，确认后按选中项选择性解压并安装。
    let _ = svc.handle_command(AppCommand::PreviewInstall("Fomod7z.7z".into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回 7z FOMOD 预览");
    assert!(preview.is_fomod);
    let _ = svc.handle_command(AppCommand::ToggleInstallOption {
        step: 0,
        group: 0,
        plugin: 0,
    });
    let _ = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: None,
    });
    let _ = wait_background(&mut svc);
    let installed = f.root.join("Mod/mods/Fomod7z");
    assert_eq!(fs::read(installed.join("plugin.esp")).unwrap(), b"core");
    assert!(installed.join("Sub/data.bin").is_file());
    assert_eq!(fs::read(installed.join("patch.esp")).unwrap(), b"patch");
    assert!(!installed.join("Unused").exists());
}

#[test]
fn fomod_existing_files_enable_game_version_and_master_patch_defaults() {
    let f = Fixture::new();
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<config>
  <moduleName>Dependency Test</moduleName>
  <installSteps>
    <installStep name="Patch Options">
      <optionalFileGroups>
        <group name="Patches" type="SelectAny">
          <plugins>
            <plugin name="Game Version Patch">
              <typeDescriptor><dependencyType>
                <defaultType name="Optional"/>
                <patterns><pattern>
                  <dependencies><fileDependency file="Data/Skyrim.esm" state="Active"/></dependencies>
                  <type name="Recommended"/>
                </pattern></patterns>
              </dependencyType></typeDescriptor>
              <files><file source="se.esp" destination=""/></files>
            </plugin>
            <plugin name="HighMod Patch">
              <typeDescriptor><dependencyType>
                <defaultType name="Optional"/>
                <patterns><pattern>
                  <dependencies><fileDependency file="Data/HighMod.esp" state="Active"/></dependencies>
                  <type name="Recommended"/>
                </pattern></patterns>
              </dependencyType></typeDescriptor>
              <files><file source="high.esp" destination=""/></files>
            </plugin>
            <plugin name="Disabled Patch">
              <typeDescriptor><dependencyType>
                <defaultType name="Optional"/>
                <patterns><pattern>
                  <dependencies><fileDependency file="Data/DisabledMod.esp" state="Active"/></dependencies>
                  <type name="Recommended"/>
                </pattern></patterns>
              </dependencyType></typeDescriptor>
              <files><file source="disabled.esp" destination=""/></files>
            </plugin>
          </plugins>
        </group>
      </optionalFileGroups>
    </installStep>
  </installSteps>
</config>"#;
    write_file(
        &f.root.join("downloads/DepPack.zip"),
        &make_zip(&[
            ("fomod/ModuleConfig.xml", xml.as_bytes()),
            ("se.esp", b"se"),
            ("high.esp", b"high"),
            ("disabled.esp", b"disabled"),
        ]),
    );
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall("DepPack.zip".into()));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回 FOMOD 预览");
    let opts = &preview.steps[0].groups[0].options;
    assert!(opts[0].selected, "游戏本体文件存在时应自动勾选游戏版本补丁");
    assert_eq!(opts[0].kind, "推荐");
    assert!(opts[1].selected, "已启用模组提供的主模组 ESP 存在时应自动勾选对应补丁");
    assert_eq!(opts[1].kind, "推荐");
    assert!(!opts[2].selected, "未安装/未启用模组的补丁不应自动勾选");
    assert_eq!(opts[2].kind, "可选");
}

#[test]
fn install_standard_fomod_config_and_root_destination_folder() {
    let f = Fixture::new();
    // 与真实 Open Shaders 结构一致：根元素 <config>、<optionalFileGroups>、
    // 必装目录 destination="."（目标模组根）。
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<config xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:noNamespaceSchemaLocation="http://qconsulting.ca/fo3/ModConfig5.0.xsd">
  <moduleName>Real Fomod</moduleName>
  <moduleImage path="fomod/images/logo.png"/>
  <requiredInstallFiles><folder source="Core" destination="."/></requiredInstallFiles>
  <installSteps order="Explicit">
    <installStep name="Plugin Build">
      <optionalFileGroups order="Explicit">
        <group name="Plugin Build" type="SelectExactlyOne">
          <plugins order="Explicit">
            <plugin name="Default build">
              <description>Default build</description>
              <files><folder source="DefaultBuild/SKSE" destination="SKSE"/></files>
              <typeDescriptor><type name="Recommended"/></typeDescriptor>
            </plugin>
            <plugin name="ClangCL build">
              <files><folder source="ClangCL/SKSE" destination="SKSE"/></files>
              <typeDescriptor><dependencyType><defaultType name="Optional"/></dependencyType></typeDescriptor>
            </plugin>
          </plugins>
        </group>
      </optionalFileGroups>
    </installStep>
  </installSteps>
</config>"#;
    write_file(
        &f.root.join("downloads/RealFomodPack.zip"),
        &make_zip(&[
            ("fomod/ModuleConfig.xml", xml.as_bytes()),
            ("fomod/images/logo.png", b"png"),
            ("Core/SKSE/Plugins/CommunityShaders.dll", b"core"),
            ("Core/Interface/Common/empty.swf", b"ui"),
            ("DefaultBuild/SKSE/Plugins/DefaultOnly.dll", b"default"),
            ("ClangCL/SKSE/Plugins/ClangOnly.dll", b"clang"),
        ]),
    );
    let mut svc = f.open();
    let _ = svc.handle_command(AppCommand::PreviewInstall("RealFomodPack.zip".into()));
    let events = wait_background(&mut svc);
    assert!(
        !events.iter().any(|e| matches!(e, AppEvent::Error(_))),
        "标准 FOMOD 不应解析失败：{events:?}"
    );
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回 FOMOD 预览");
    assert!(preview.is_fomod);
    assert_eq!(preview.module_name, "Real Fomod");
    assert_eq!(preview.steps.len(), 1);
    assert_eq!(preview.steps[0].groups.len(), 1);
    assert!(preview.steps[0].groups[0].options[0].selected);
    assert!(!preview.steps[0].groups[0].options[1].selected);

    let _ = svc.handle_command(AppCommand::ConfirmInstall {
        mode: InstallMode::New,
        name: None,
    });
    let events = wait_background(&mut svc);
    assert!(
        events.iter().any(|e| matches!(e, AppEvent::InstallFinished { is_fomod: true, .. })),
        "{events:?}"
    );
    let installed = f.root.join("Mod/mods/RealFomodPack");
    assert_eq!(fs::read(installed.join("SKSE/Plugins/CommunityShaders.dll")).unwrap(), b"core");
    assert_eq!(fs::read(installed.join("Interface/Common/empty.swf")).unwrap(), b"ui");
    assert_eq!(fs::read(installed.join("SKSE/Plugins/DefaultOnly.dll")).unwrap(), b"default");
    assert!(!installed.join("SKSE/Plugins/ClangOnly.dll").exists());
    assert!(!installed.join("fomod").exists());
}

#[test]
fn folder_install_preview_conflict_and_three_modes() {
    let f = Fixture::new();
    let src_parent = f.root.join("MySource");
    let src = src_parent.join("HighMod");
    write_file(&src.join("newfile.txt"), b"new");
    write_file(&src.join("Textures/A.dds"), b"override");
    let mut svc = f.open();

    // 应用内资源管理器选择器：列出子目录与当前路径
    let events = svc.handle_command(AppCommand::BrowseInstallFolder(Some(
        src_parent.to_string_lossy().to_string(),
    )));
    let picker = events
        .iter()
        .find_map(|e| match e {
            AppEvent::ExplorerPicker(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回 ExplorerPicker 事件");
    assert_eq!(picker.purpose, PickerPurpose::InstallMod);
    assert!(picker.entries.iter().any(|e| e.name == "HighMod" && e.is_dir));
    assert!(picker.current.ends_with("MySource"));
    assert!(!picker.places.is_empty(), "应带快捷位置列表");

    // 预览同名文件夹：不写盘，并报告同名冲突
    let _ = svc.handle_command(AppCommand::PreviewInstallFolder(
        src.to_string_lossy().to_string(),
    ));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回安装预览");
    assert!(preview.is_folder);
    assert_eq!(preview.install_name, "HighMod");
    assert_eq!(preview.conflict_with.as_deref(), Some("HighMod"));
    assert!(f.root.join("Mod/mods/HighMod/HighMod.esp").is_file(), "预览不得改动已有模组");

    // 替换安装：清空后重装，保留原启停状态
    let _ = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::Replace, name: None });
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallFinished { mode: InstallMode::Replace, .. })));
    let high = f.root.join("Mod/mods/HighMod");
    assert!(high.join("newfile.txt").is_file());
    assert!(high.join("Textures/A.dds").is_file());
    assert!(!high.join("HighMod.esp").exists(), "替换应清空旧文件");
    let replaced_meta = fs::read_to_string(high.join("meta.ini")).unwrap();
    assert!(replaced_meta.contains("notes=high"), "替换应保留原备注：{replaced_meta}");
    assert!(replaced_meta.contains("version=high1"), "替换在来源未提供版本时应保留原版本：{replaced_meta}");
    assert!(!replaced_meta.contains("modid="), "替换不应继承旧 N 网 ID：{replaced_meta}");
    assert!(fs::read_to_string(f.uk().join("modlist.txt")).unwrap().contains("+HighMod"));

    // 覆盖安装：同名覆盖、其余保留
    write_file(&high.join("keepme.txt"), b"keep");
    let _ = svc.handle_command(AppCommand::PreviewInstallFolder(
        src.to_string_lossy().to_string(),
    ));
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回安装预览");
    assert_eq!(preview.conflict_with.as_deref(), Some("HighMod"));
    let _ = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::Merge, name: None });
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallFinished { mode: InstallMode::Merge, .. })));
    assert!(high.join("keepme.txt").is_file(), "覆盖安装应保留旧文件");
    assert!(high.join("newfile.txt").is_file());
    assert_eq!(fs::read(high.join("Textures/A.dds")).unwrap(), b"override");

    // 新增安装：自动取不冲突的新名称并启用
    let _ = svc.handle_command(AppCommand::PreviewInstallFolder(
        src.to_string_lossy().to_string(),
    ));
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::InstallPreview(_))));
    let ev = svc.handle_command(AppCommand::ConfirmInstall { mode: InstallMode::New, name: None });
    assert!(!ev.iter().any(|e| matches!(e, AppEvent::Error(_))), "{ev:?}");
    let events = wait_background(&mut svc);
    let new_name = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallFinished { name, mode: InstallMode::New, .. } => Some(name.clone()),
            _ => None,
        })
        .expect("新增安装应完成");
    assert_ne!(new_name, "HighMod");
    assert!(f.root.join("Mod/mods").join(&new_name).join("newfile.txt").is_file());
    assert!(svc.state().mods.iter().any(|m| m.name == new_name && m.active));
}

#[test]
fn download_metadata_and_source_resolution_without_launching_tools() {
    let f = Fixture::new();
    write_file(&f.root.join("downloads/foo.zip"), b"zip");
    let mut svc = f.open();
    // 下载来源除了内存表还原子持久化到 cache/download_sources.ini，旧版独立来源缓存不再生成。
    svc.remember_download_source(
        "foo.zip",
        DownloadMeta {
            mod_id: Some("123".into()),
            mod_name: Some("Foo Mod".into()),
            author: Some("Tester".into()),
            version: Some("1.2".into()),
            url: None,
        },
    );
    let _ = svc.handle_command(AppCommand::Refresh);
    assert!(!f.root.join("download_meta.ini").exists());
    assert!(!f.root.join("cache/download_meta.ini").exists());
    assert!(f.root.join("cache/download_sources.ini").is_file());
    assert_eq!(
        svc.state().download_meta_for("FOO.ZIP").and_then(|m| m.source_url()).as_deref(),
        Some("https://www.nexusmods.com/skyrimspecialedition/mods/123")
    );
    let events = svc.handle_command(AppCommand::LoadDownloadInfo("foo.zip".into()));
    let info = events
        .iter()
        .find_map(|e| match e {
            AppEvent::DownloadInfo(d) => Some(d.clone()),
            _ => None,
        })
        .expect("应返回下载项信息");
    assert!(info.is_zip && !info.is_dir);
    assert_eq!(info.size, 3);
    assert_eq!(info.meta.mod_id.as_deref(), Some("123"));
    assert_eq!(info.meta.mod_name.as_deref(), Some("Foo Mod"));
    assert_eq!(info.installed_mod, None);
    assert!(svc.download_source_url("foo.zip").is_some());
    // 未记录来源时只返回错误，不启动浏览器
    let events = svc.handle_command(AppCommand::OpenDownloadSource("bar".into()));
    assert!(events.iter().any(|e| matches!(e, AppEvent::Error(m) if m.contains("未记录来源网页"))));

    // 资源管理器目标映射（只解析路径，不启动 explorer.exe）
    let ow = svc.resolve_explorer_target(&ExplorerTarget::Overwrite).unwrap();
    assert_eq!(ow, f.root.join("overwrite"));
    let high_id = mod_id(svc.state(), "HighMod");
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::Mod(high_id)).unwrap(),
        f.root.join("Mod/mods/HighMod")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::PluginSource("游戏本体".into())).unwrap(),
        f.root.join("game/Data")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::PluginSource("Overwrite".into())).unwrap(),
        f.root.join("overwrite")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::PluginSource("HighMod".into())).unwrap(),
        f.root.join("Mod/mods/HighMod")
    );
    assert!(svc.resolve_explorer_target(&ExplorerTarget::PluginSource("缺失".into())).is_err());

    // “管理文件”菜单的 11 个文件夹目标映射（只解析路径，不启动资源管理器）
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::GameFolder).unwrap(),
        f.root.join("game")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::IniFolder).unwrap(),
        f.root.join("profiles/UK")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::ProfilesFolder).unwrap(),
        f.root.join("profiles")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::ModsFolder).unwrap(),
        f.root.join("Mod/mods")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::DownloadsFolder).unwrap(),
        f.root.join("downloads")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::InstanceFolder).unwrap(),
        svc.state().instance_path.parent().unwrap().to_path_buf()
    );
    fs::create_dir_all(f.root.join("profiles/UK/documents")).unwrap();
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::MyGamesFolder).unwrap(),
        f.root.join("profiles/UK/documents")
    );
    // 新目录不要求预先存在，打开时由资源管理器处理
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::ThemesFolder).unwrap(),
        f.root.join("themes")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::LanguagesFolder).unwrap(),
        f.root.join("languages")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::PluginsFolder).unwrap(),
        f.root.join("plugins")
    );
    assert_eq!(
        svc.resolve_explorer_target(&ExplorerTarget::LogsFolder).unwrap(),
        f.root.join("logs")
    );
}

#[test]
fn zip_summary_reads_only_tail_and_central_directory() {
    let f = Fixture::new();
    let bytes = make_zip(&[
        ("readme.txt", b"hello"),
        ("fomod/ModuleConfig.xml", b"<config/>"),
        ("textures/a.dds", &[7u8; 512]),
    ]);
    let path = f.root.join("test-central.zip");
    fs::write(&path, &bytes).unwrap();
    let expect = mossc_core::archive::summarize_zip(&bytes).unwrap();
    let got = crate::install::inspect_zip_archive_file(&path).unwrap().0;
    assert_eq!(got, expect);
    assert_eq!(got.file_count, 3);
    assert!(got.has_fomod);
    assert_eq!(got.uncompressed_bytes, 5 + 9 + 512);
    // 损坏文件/过短文件返回 Err 而不是 panic。
    let bad = f.root.join("bad.zip");
    fs::write(&bad, b"PK").unwrap();
    assert!(crate::install::inspect_zip_archive_file(&bad).is_err());
}

#[test]
fn zip_packages_install_mod_plugin_and_language_and_hide_dot_entries() {
    let f = Fixture::new();
    let mut svc = f.open();
    let src = f.root.join("external_src");
    fs::create_dir_all(&src).unwrap();
    write_file(&src.join(".secret"), b"hidden");
    write_file(&src.join("visible.txt"), b"ok");
    let events = svc.handle_command(AppCommand::BrowseInstallFolder(Some(
        src.to_string_lossy().to_string(),
    )));
    let picker = events
        .iter()
        .find_map(|e| match e {
            AppEvent::ExplorerPicker(p) => Some(p.clone()),
            _ => None,
        })
        .expect("应返回资源管理器数据");
    assert!(picker.entries.iter().any(|e| e.name == "visible.txt"));
    assert!(
        !picker.entries.iter().any(|e| e.name == ".secret"),
        "安装选择器不得显示隐藏文件"
    );

    // 任意位置的 mod ZIP 压缩包可直接预览。
    let mod_zip = src.join("PickedMod.zip");
    write_file(
        &mod_zip,
        &make_zip(&[("Data/picked.txt", b"picked")]),
    );
    let ev = svc.handle_command(AppCommand::PreviewInstallArchive(
        mod_zip.to_string_lossy().to_string(),
    ));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let events = wait_background(&mut svc);
    let preview = events
        .iter()
        .find_map(|e| match e {
            AppEvent::InstallPreview(p) => Some(p.clone()),
            _ => None,
        })
        .expect("ZIP 应生成安装预览");
    assert_eq!(preview.install_name, "PickedMod");
    // 任意位置选择的压缩包也在数据根 downloads 内创建隐藏临时解压目录，并立即清理。
    let work_dir = fs::read_dir(f.root.join("downloads"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with(".mossc-install-"))
                .unwrap_or(false)
        })
        .expect("外部压缩包的解压目录应统一位于 downloads 内");
    assert_eq!(work_dir.parent(), Some(f.root.join("downloads").as_path()));
    assert_eq!(
        fs::read_dir(&src)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".mossc-"))
            .count(),
        0,
        "不应在来源目录遗留临时目录"
    );
    let _ = svc.handle_command(AppCommand::CancelInstall);
    wait_until(|| !work_dir.exists());
    assert!(!work_dir.exists(), "取消后 downloads 内临时目录应清理");

    // 插件 ZIP（根目录套一层插件文件夹）。
    let plugin_zip = src.join("PyPlugin.zip");
    write_file(
        &plugin_zip,
        &make_zip(&[
            (
                "PyTool/plugin.toml",
                b"format = 1\nid = \"py-zip\"\nname = \"Zip Plugin\"\nversion = \"1.0.0\"\nruntime = \"python\"\nentry = \"main.py\"\n",
            ),
            ("PyTool/main.py", b"print('zip')\n"),
        ]),
    );
    let ev = svc.handle_command(AppCommand::InstallPluginFolder(
        plugin_zip.to_string_lossy().to_string(),
    ));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(f.root.join("plugins/py-zip/main.py").is_file());

    // 语言 ZIP（语言 TOML 位于子目录）。
    let lang_zip = src.join("LangPack.zip");
    write_file(
        &lang_zip,
        &make_zip(&[(
            "Lang/ja-extra.toml",
            "format = 1\nid = \"ja-extra\"\nname = \"日本語\"\nbase = \"zh-CN\"\n[strings]\n\"设置\" = \"設定\"\n".as_bytes(),
        )]),
    );
    let ev = svc.handle_command(AppCommand::InstallExtensionFile {
        kind: ExtensionKind::Language,
        path: lang_zip.to_string_lossy().to_string(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(f.root.join("languages/ja-extra.toml").is_file());
    let _ = mossc_vfs::remove_tree_fast(&src);
}

#[test]
fn download_options_persist_and_retry_requires_known_task() {
    let f = Fixture::new();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::SetDownloadOptions {
        speed_limit_kbps: 2048,
        retry_count: 99,
        max_concurrent: 0,
    });
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let text = read_text(&f.root.join("settings.toml"));
    assert!(text.contains("download_speed_limit_kbps = 2048"), "{text}");
    assert!(text.contains("download_retry_count = 10"), "{text}");
    assert!(text.contains("download_max_concurrent = 1"), "{text}");
    let reloaded = LauncherSettings::load(&f.root).unwrap();
    assert_eq!(reloaded.download_speed_limit_kbps, 2048);
    assert_eq!(reloaded.download_retry_count, 10);
    assert_eq!(reloaded.download_max_concurrent, 1);

    // 不存在的任务重试给出明确错误；取消未知任务返回提示。
    let ev = svc.handle_command(AppCommand::RetryDownload(999));
    assert!(error_text_opt(&ev).unwrap_or_default().contains("未找到该下载任务"));
    let ev = svc.handle_command(AppCommand::CancelDownload(999));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
}

#[test]
fn legacy_download_meta_files_are_removed_without_creating_cache() {
    let f = Fixture::new();
    fs::create_dir_all(f.root.join("cache")).unwrap();
    write_file(
        &f.root.join("download_meta.ini"),
        b"[pack.zip]\nurl=https://www.nexusmods.com/skyrimspecialedition/mods/123\nmodid=123\n",
    );
    write_file(&f.root.join("download_meta.ini.autosave"), b"old");
    write_file(&f.root.join("cache/download_meta.ini"), b"[old.zip]\nmodid=1\n");
    write_file(&f.root.join("cache/download_meta.ini.autosave"), b"old");
    let _svc = f.open();
    assert!(!f.root.join("download_meta.ini").exists(), "旧顶层来源文件应清理");
    assert!(!f.root.join("download_meta.ini.autosave").exists());
    assert!(!f.root.join("cache/download_meta.ini").exists(), "旧缓存来源文件应清理");
    assert!(!f.root.join("cache/download_meta.ini.autosave").exists());
}

#[test]
fn downloads_hidden_temp_dirs_are_filtered_and_cleaned_on_startup() {
    let f = Fixture::new();
    let stale = f.root.join("downloads/.mossc-install-stale");
    fs::create_dir_all(&stale).unwrap();
    write_file(&stale.join("leftover.txt"), b"x");
    let svc = f.open();
    wait_until(|| !stale.exists());
    assert!(!stale.exists(), "启动后应在后台清理上次遗留的隐藏解压目录");
    let live = f.root.join("downloads/.mossc-install-live");
    fs::create_dir_all(&live).unwrap();
    let rows = svc.collect_downloads();
    assert!(
        rows.iter().all(|r| !r.name.starts_with(".mossc-")),
        "下载列表不应显示隐藏解压目录"
    );
    let _ = mossc_vfs::remove_tree_fast(&live);
}

