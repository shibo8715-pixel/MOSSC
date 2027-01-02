//! 变更范围描述：命令或历史操作完成写盘后声明需要刷新的状态范围，
//! 由状态层统一路由到全量或增量刷新，避免各处命令自行选择刷新方式。

use std::path::PathBuf;

/// 状态刷新范围。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RefreshScope {
    /// 无需刷新状态（例如仅返回错误或只更新纯提示信息）。
    #[default]
    None,
    /// 仅有这些模组目录的 `meta.ini` 发生变化，只需增量刷新对应模组行与健康检查。
    MetaDirs(Vec<PathBuf>),
    /// 需要完整重建状态（列表、插件、虚拟 Data 或目录结构变化等）。
    Full,
}

impl RefreshScope {
    /// 合并两个刷新范围：`Full` 优先级最高，两个 `MetaDirs` 去重合并。
    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Full, _) | (_, Self::Full) => Self::Full,
            (Self::None, other) => other,
            (this, Self::None) => this,
            (Self::MetaDirs(mut a), Self::MetaDirs(b)) => {
                for dir in b {
                    if !a.contains(&dir) {
                        a.push(dir);
                    }
                }
                Self::MetaDirs(a)
            }
        }
    }
}

/// 一次操作完成后的变更描述。后续扩展新的失效域时由这里统一声明并合并。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    refresh: RefreshScope,
}

impl ChangeSet {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn full() -> Self {
        Self {
            refresh: RefreshScope::Full,
        }
    }

    pub fn meta_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            refresh: RefreshScope::MetaDirs(vec![dir.into()]),
        }
    }

    pub fn meta_dirs<I, P>(dirs: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        let mut out: Vec<PathBuf> = Vec::new();
        for dir in dirs {
            let dir = dir.into();
            if !out.contains(&dir) {
                out.push(dir);
            }
        }
        if out.is_empty() {
            Self::none()
        } else {
            Self {
                refresh: RefreshScope::MetaDirs(out),
            }
        }
    }

    pub fn refresh_scope(&self) -> &RefreshScope {
        &self.refresh
    }

    pub fn into_refresh_scope(self) -> RefreshScope {
        self.refresh
    }

    pub fn merge(self, other: Self) -> Self {
        Self {
            refresh: self.refresh.merge(other.refresh),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_set_merges_meta_dirs_and_prefers_full() {
        let a = ChangeSet::meta_dir("mods/A");
        let b = ChangeSet::meta_dirs(vec![PathBuf::from("mods/A"), PathBuf::from("mods/B")]);
        let merged = a.clone().merge(b.clone());
        assert_eq!(
            merged.refresh_scope(),
            &RefreshScope::MetaDirs(vec![PathBuf::from("mods/A"), PathBuf::from("mods/B")])
        );
        assert_eq!(ChangeSet::none().merge(a).refresh_scope(), &RefreshScope::MetaDirs(vec![PathBuf::from("mods/A")]));
        let full = merged.merge(ChangeSet::full());
        assert_eq!(full.refresh_scope(), &RefreshScope::Full);
    }
}
