//! 下载区：下载列表、NXM 链接、下载信息、重装预览与删除下载项。

use super::*;
use super::helpers::*;
use std::collections::BTreeSet;

impl AppService {
    /// 下载项 → 已安装模组名映射（由各模组 meta.ini 的 installationFile 反查）。
    pub(super) fn download_installed_map(&mut self) -> BTreeMap<String, String> {
        let mods: Vec<(String, PathBuf)> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state != ModState::Unmanaged)
            .map(|e| (e.name.clone(), self.mods_dir.join(&e.name)))
            .collect();
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        for (name, dir) in mods {
            let meta = self.meta_cache_entry(&dir).meta;
            if let Some(f) = meta.and_then(|m| m.installation_file) {
                let key = f.trim().to_ascii_lowercase();
                if !key.is_empty() {
                    map.entry(key).or_insert(name);
                }
            }
        }
        map
    }

    /// 下载项“重新安装”：仅当已有模组由该下载项安装时进入安装预览（同名冲突时再选替换/覆盖/新增）。
    pub(super) fn cmd_preview_reinstall(&mut self, file_name: String) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&file_name)?;
        let map = self.download_installed_map();
        if !map.contains_key(&file_name.to_ascii_lowercase()) {
            return Err(AppError(format!(
                "下载项“{file_name}”尚未安装为模组，请先使用“安装模组”"
            )));
        }
        self.cmd_preview_install(file_name)
    }

    /// 模组自身 `meta.ini` 的来源字段转换为统一下载来源结构。
    pub(super) fn download_meta_from_mod_meta(meta: &mossc_core::meta::ModMeta) -> DownloadMeta {
        DownloadMeta {
            url: meta.url.clone(),
            mod_id: meta.modid.clone(),
            mod_name: None,
            author: None,
            version: meta.version.clone(),
        }
    }

    /// 下载项当前对应的已安装模组名（按 `installationFile` 反查）。
    pub(super) fn installed_mod_name_for_download(&mut self, file_name: &str) -> Option<String> {
        self.download_installed_map()
            .get(&file_name.to_ascii_lowercase())
            .cloned()
    }

    /// 记录下载项的 N 网来源并原子持久化到 `cache/download_sources.ini`（重启后仍可用 N 网 ID 识别重复安装）。
    pub(crate) fn remember_download_source(&mut self, file_name: &str, meta: DownloadMeta) {
        let key = file_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        self.downloads.sources.insert(key, meta.clone());
        self.state_mut()
            .download_meta
            .insert(file_name.to_owned(), meta);
        self.persist_download_sources();
    }

    pub(super) fn persist_download_sources(&mut self) {
        if let Err(e) = crate::download_sources::save(&self.root, &self.downloads.sources) {
            self.load_warnings
                .push(format!("写入下载项 N 网来源记录失败：{e}"));
        }
    }

    /// 旧版本下载文件缺失来源记录时的恢复：只从文件名中的纯数字分段提取候选 N 网模组 ID，
    /// 并且只在它与某个已安装模组 `meta.ini` 的 N 网 ID 精确相等时采用；不按模组名/封装包名判身份。
    fn infer_source_meta_from_existing(&mut self, file_name: &str) -> Option<DownloadMeta> {
        let existing = self.existing_mods();
        let ids: BTreeSet<String> = existing
            .iter()
            .filter_map(|m| m.nexus_id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        if ids.is_empty() {
            return None;
        }
        let mut matched: Option<String> = None;
        for token in file_name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| t.len() >= 3 && t.chars().all(|c| c.is_ascii_digit()))
        {
            // 4 位年份（如 2026）可能是下载时间戳，不作为 ID 匹配。
            if token.len() == 4
                && token
                    .parse::<u32>()
                    .is_ok_and(|n| (1990..=2100).contains(&n))
            {
                continue;
            }
            if !ids.contains(token) {
                continue;
            }
            if matched.as_deref().is_some_and(|prev| prev != token) {
                return None;
            }
            matched = Some(token.to_owned());
        }
        let mod_id = matched?;
        Some(DownloadMeta {
            url: Some(format!(
                "https://www.nexusmods.com/skyrimspecialedition/mods/{mod_id}"
            )),
            mod_id: Some(mod_id.clone()),
            mod_name: existing
                .iter()
                .find(|m| m.nexus_id.as_deref() == Some(mod_id.as_str()))
                .map(|m| m.name.clone()),
            author: None,
            version: None,
        })
    }

    /// 安装预览使用的来源元数据：优先本次运行期下载记录，其次从已安装模组自身 `meta.ini` 恢复。
    /// 这样重启后重新安装同一封装包时仍能保留 N 网 ID / 来源 URL，而不是按无来源的新包处理。
    pub(super) fn install_source_meta(&mut self, file_name: &str) -> DownloadMeta {
        let key = file_name.to_ascii_lowercase();
        let installed_mod = self.installed_mod_name_for_download(file_name);
        let mut meta = installed_mod
            .and_then(|name| self.peek_mod_meta(&self.mods_dir.join(name)))
            .map(|m| Self::download_meta_from_mod_meta(&m))
            .unwrap_or_default();
        if let Some(cached) = self.downloads.sources.get(&key).cloned() {
            if meta.url.is_none() {
                meta.url = cached.url;
            }
            if meta.mod_id.is_none() {
                meta.mod_id = cached.mod_id;
            }
            if meta.mod_name.is_none() {
                meta.mod_name = cached.mod_name;
            }
            if meta.author.is_none() {
                meta.author = cached.author;
            }
            if meta.version.is_none() {
                meta.version = cached.version;
            }
        }
        if meta.nexus_mod_id().is_none() {
            if let Some(inferred) = self.infer_source_meta_from_existing(file_name) {
                if meta.url.is_none() {
                    meta.url = inferred.url;
                }
                if meta.mod_id.is_none() {
                    meta.mod_id = inferred.mod_id;
                }
                if meta.mod_name.is_none() {
                    meta.mod_name = inferred.mod_name;
                }
                self.downloads.sources.insert(key, meta.clone());
                self.persist_download_sources();
            }
        }
        meta
    }

    /// 查询下载项来源网页：已安装模组以模组自身 meta.ini 为准，未安装项仅查本次运行期内存来源。
    pub(super) fn download_source_url(&mut self, file_name: &str) -> Option<String> {
        let key = file_name.to_ascii_lowercase();
        if let Some(mod_name) = self.download_installed_map().get(&key).cloned() {
            let mod_dir = self.mods_dir.join(&mod_name);
            if let Some(m) = self.peek_mod_meta(&mod_dir) {
                if let Some(url) = Self::mod_meta_source_url(&m) {
                    return Some(url);
                }
            }
        }
        self.downloads.sources
            .get(&key)
            .and_then(|m| m.source_url())
    }

    pub(super) fn cmd_open_download_source(&mut self, file_name: String) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&file_name)?;
        let Some(url) = self.download_source_url(&file_name) else {
            return Err(AppError(format!(
                "下载项“{file_name}”未记录来源网页（已安装模组可在自身 meta.ini 中补充 url/modid）"
            )));
        };
        open_in_browser(&url)?;
        Ok(vec![AppEvent::Status(format!(
            "已在浏览器打开下载项“{file_name}”的来源网页"
        ))])
    }

    pub(super) fn cmd_load_download_info(&mut self, file_name: String) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&file_name)?;
        let path = self.root.join("downloads").join(&file_name);
        let md = fs::symlink_metadata(&path)
            .map_err(|e| AppError(format!("读取下载项失败（{file_name}）：{e}")))?;
        let is_dir = md.is_dir();
        let (size, modified) = if is_dir {
            (directory_usage(&path).1, None)
        } else {
            let modified = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| format!("{} UTC", UtcDateTime::from_unix_seconds(d.as_secs() as i64).format_iso()));
            (md.len(), modified)
        };
        let installed_mod = self.installed_mod_name_for_download(&file_name);
        // 已安装模组优先使用模组自身 meta.ini；本次运行刚下载未安装的项使用内存来源信息。
        let meta = self.install_source_meta(&file_name);
        Ok(vec![AppEvent::DownloadInfo(DownloadInfoData {
            name: file_name.clone(),
            path: path.to_string_lossy().to_string(),
            is_dir,
            size,
            modified,
            meta,
            installed_mod,
            is_zip: !is_dir && crate::install::is_supported_archive_name(&file_name),
        })])
    }

    /// 当前下载器选项（来自设置）。
    pub(super) fn download_options(&self) -> crate::download::DownloadOptions {
        crate::download::DownloadOptions {
            speed_limit_kbps: self.settings.download_speed_limit_kbps,
            retry_count: self.settings.download_retry_count.max(1),
        }
    }

    /// 拉起一个下载后台任务（调用方需保证并发槽位可用）。
    pub(super) fn spawn_download_job(&mut self, id: u64, link: nxm::NxmLink, api_key: String) {
        let options = self.download_options();
        let handle = crate::download::spawn_nxm_download(
            self.root.clone(),
            api_key,
            id,
            link,
            options,
        );
        self.downloads.jobs.push(handle);
    }

    /// 按并发上限从队列中拉起等待任务。
    pub(super) fn pump_download_queue(&mut self) {
        let max_concurrent = self.settings.download_max_concurrent.clamp(1, 8) as usize;
        let api_key = self.settings.nexus_api_key.trim().to_owned();
        while self.downloads.jobs.len() < max_concurrent {
            let Some((id, link)) = self.downloads.queue.pop_front() else {
                break;
            };
            self.spawn_download_job(id, link, api_key.clone());
        }
    }

    /// 把链接加入队列或立即开始（并发未满时）。
    pub(super) fn enqueue_or_start_download(&mut self, id: u64, link: nxm::NxmLink, api_key: String) {
        let max_concurrent = self.settings.download_max_concurrent.clamp(1, 8) as usize;
        if self.downloads.jobs.len() < max_concurrent {
            self.spawn_download_job(id, link, api_key);
        } else {
            self.downloads.queue.push_back((id, link));
        }
        self.state_mut().downloads_active = self.downloads.jobs.len() + self.downloads.queue.len();
    }

    /// 受理 N 网 nxm:// 链接：校验链接与 API Key 后在后台解析 CDN 并开始下载（超过并发上限时排队）。
    pub(super) fn cmd_handle_nxm_link(&mut self, raw: String) -> Result<Vec<AppEvent>, AppError> {
        let link = nxm::parse_nxm_url(&raw)
            .map_err(|e| AppError(format!("无法处理 N 网下载链接：{}", e.0)))?;
        let api_key = self.settings.nexus_api_key.trim().to_owned();
        if api_key.is_empty() {
            return Ok(vec![
                AppEvent::Error(
                    "尚未配置 N 网 API Key：请先在 设置 → Nexus Mods 填写用户名并粘贴 API Key 保存，再回到 N 网重新点击“模组管理器下载（Mod Manager Download）”"
                        .into(),
                ),
                AppEvent::OpenNexusSettings,
            ]);
        }
        if api_key.chars().any(|c| c == '\r' || c == '\n') {
            return Err(AppError(
                "N 网 API Key 含非法换行字符，请在 设置 → Nexus Mods 重新填写".into(),
            ));
        }
        self.downloads.next_id += 1;
        let id = self.downloads.next_id;
        self.downloads.links.insert(id, link.clone());
        self.enqueue_or_start_download(id, link.clone(), api_key);
        let queued = self.downloads.queue.iter().any(|(qid, _)| *qid == id);
        if let Some(job) = self.downloads.jobs.iter().find(|j| j.id == id) {
            let snapshot = job.snapshot();
            self.state_mut().download_tasks.push(snapshot);
        }
        Ok(vec![
            AppEvent::Status(if queued {
                format!(
                    "收到 N 网下载链接：模组 #{} / 文件 #{}，已加入下载队列（排队 {} 项）",
                    link.mod_id,
                    link.file_id,
                    self.downloads.queue.len()
                )
            } else {
                format!(
                    "收到 N 网下载链接：模组 #{} / 文件 #{}，正在解析下载地址…",
                    link.mod_id, link.file_id
                )
            }),
            AppEvent::DownloadTaskStarted { id },
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    /// 重试失败/取消的下载任务：保留同一任务行并从断点临时文件续传。
    pub(super) fn cmd_retry_download(&mut self, id: u64) -> Result<Vec<AppEvent>, AppError> {
        let Some(link) = self.downloads.links.get(&id).cloned() else {
            return Err(AppError("未找到该下载任务的原始链接，无法重试".into()));
        };
        let api_key = self.settings.nexus_api_key.trim().to_owned();
        if api_key.is_empty() {
            return Err(AppError(
                "未配置 N 网 API Key，请先在设置 → Nexus Mods 中填写".into(),
            ));
        }
        let Some(pos) = self.downloads.finished_tasks.iter().position(|t| t.id == id) else {
            return Err(AppError("该下载任务仍在进行中或已关闭".into()));
        };
        let old = self.downloads.finished_tasks.remove(pos);
        if old.phase != DownloadPhase::Failed && old.phase != DownloadPhase::Canceled {
            self.downloads.finished_tasks.insert(pos, old.clone());
            return Err(AppError("只有失败或已取消的任务可以重试".into()));
        }
        self.enqueue_or_start_download(id, link, api_key);
        let queued = self.downloads.queue.iter().any(|(qid, _)| *qid == id);
        let mut events = vec![
            AppEvent::Status(if queued {
                format!("已将“{}”重新加入下载队列", old.file_name)
            } else {
                format!("正在从断点续传重试：{}", old.file_name)
            }),
            AppEvent::DownloadTaskStarted { id },
        ];
        let (mut poll_events, rebuilt) = self.poll_download_jobs();
        events.append(&mut poll_events);
        if rebuilt {
            events.push(AppEvent::StateUpdated(self.state.clone()));
        } else {
            events.push(AppEvent::StateUpdated(self.state.clone()));
        }
        Ok(events)
    }

    pub(super) fn cmd_set_download_options(
        &mut self,
        speed_limit_kbps: u32,
        retry_count: u32,
        max_concurrent: u32,
    ) -> Result<Vec<AppEvent>, AppError> {
        let speed_limit_kbps = speed_limit_kbps.min(1_000_000);
        let retry_count = retry_count.clamp(1, 10);
        let max_concurrent = max_concurrent.clamp(1, 8);
        self.settings.download_speed_limit_kbps = speed_limit_kbps;
        self.settings.download_retry_count = retry_count;
        self.settings.download_max_concurrent = max_concurrent;
        LauncherSettings::save(&self.settings_root, &self.settings)?;
        self.pump_download_queue();
        Ok(vec![
            AppEvent::Status(format!(
                "下载选项已保存：{}，失败重试 {} 次，并发 {}",
                if speed_limit_kbps == 0 {
                    "不限速".to_owned()
                } else {
                    format!("限速 {} KB/s", speed_limit_kbps)
                },
                retry_count,
                max_concurrent
            )),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    pub(super) fn cmd_cancel_download(&mut self, id: u64) -> Result<Vec<AppEvent>, AppError> {
        if let Some(pos) = self.downloads.queue.iter().position(|(qid, _)| *qid == id) {
            let (qid, qlink) = self.downloads.queue.remove(pos).unwrap();
            self.downloads.finished_tasks.push(DownloadTaskData {
                id: qid,
                mod_id: qlink.mod_id,
                file_id: qlink.file_id,
                mod_name: format!("模组 #{}", qlink.mod_id),
                file_name: format!("文件 #{}", qlink.file_id),
                version: None,
                phase: DownloadPhase::Canceled,
                downloaded: 0,
                total: 0,
                speed_bps: 0,
                connections: 0,
                link_count: 0,
                error: Some("已取消（排队中）".into()),
                done: true,
                succeeded: false,
            });
            self.poll_download_jobs();
            return Ok(vec![
                AppEvent::Status("已取消排队中的下载任务".into()),
                AppEvent::StateUpdated(self.state.clone()),
            ]);
        }
        if let Some(job) = self.downloads.jobs.iter().find(|j| j.id == id) {
            job.request_cancel();
            return Ok(vec![
                AppEvent::Status("正在取消下载任务（断点已保留）…".into()),
                AppEvent::StateUpdated(self.state.clone()),
            ]);
        }
        Ok(vec![AppEvent::Status("该下载任务已结束，无需取消".into())])
    }

    pub(super) fn cmd_dismiss_download_task(&mut self, id: u64) -> Result<Vec<AppEvent>, AppError> {
        let before = self.downloads.finished_tasks.len();
        self.downloads.finished_tasks.retain(|t| t.id != id);
        if self.downloads.finished_tasks.len() == before {
            return Ok(vec![AppEvent::Status("该下载任务仍在进行中，不能关闭".into())]);
        }
        self.downloads.links.remove(&id);
        self.state_mut()
            .download_tasks
            .retain(|t| t.id != id || t.phase.is_active());
        Ok(vec![
            AppEvent::Status("已关闭下载任务提示".into()),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    pub(super) fn cmd_register_nxm_protocol(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let exe = std::env::current_exe()
            .map_err(|e| AppError(format!("无法获取 MOSSC 程序路径：{e}")))?;
        nxm::register_nxm_protocol(&exe)?;
        Ok(vec![AppEvent::Status(
            "已将 nxm:// 协议关联到当前 MOSSC 程序；现在可在 N 网点击“模组管理器下载”".into(),
        )])
    }

    pub(super) fn cmd_delete_download(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&name)?;
        let downloads_dir = self.root.join("downloads");
        let src = downloads_dir.join(&name);
        let md = fs::symlink_metadata(&src)
            .map_err(|e| AppError(format!("下载项“{name}”不存在或无法访问：{e}")))?;
        if md.file_type().is_symlink() {
            return Err(AppError(format!("拒绝删除符号链接：{name}")));
        }
        let is_dir = md.is_dir();
        let result = if is_dir {
            mossc_vfs::remove_tree_fast(&src)
        } else {
            fs::remove_file(&src)
        };
        result.map_err(|e| AppError(format!("删除下载项“{name}”失败：{e}")))?;
        if self.downloads.sources.remove(&name.to_ascii_lowercase()).is_some() {
            self.persist_download_sources();
        }
        self.refresh_full();
        Ok(self.ok_state(format!("已删除下载项“{name}”")))
    }

    pub(super) fn collect_downloads(&self) -> Vec<FileRow> {
        let dir = self.root.join("downloads");
        list_top_level_entries(&dir)
    }
}
