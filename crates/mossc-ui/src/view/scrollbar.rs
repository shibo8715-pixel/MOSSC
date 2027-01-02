//! 滚动条交互状态与展开/拖动/动画代次管理（模组列表、插件列表与辅助页签滚动条）。

use super::*;

impl MosscWindow {
    /// 自绘滚动条是否处于展开/可见状态（鼠标悬停或正在拖动）。
    pub fn scrollbar_expanded(&self, is_mods: bool) -> bool {
        let hovered = if is_mods {
            self.scrollbar_hover_mods
        } else {
            self.scrollbar_hover_plugins
        };
        hovered || self.scrollbar_dragging(is_mods)
    }

    pub(crate) fn scrollbar_dragging(&self, is_mods: bool) -> bool {
        matches!(
            (&self.drag, is_mods),
            (Some(DragKind::ModScrollbar), true) | (Some(DragKind::PluginScrollbar), false)
        )
    }

    /// 更新某个列表滚动条的悬停状态，并在展开目标变化时推进动画代数。
    pub(crate) fn set_scrollbar_hover(&mut self, is_mods: bool, hovered: bool, cx: &mut Context<Self>) {
        let slot = if is_mods {
            &mut self.scrollbar_hover_mods
        } else {
            &mut self.scrollbar_hover_plugins
        };
        if *slot != hovered {
            *slot = hovered;
            self.sync_scrollbar_anim();
            cx.notify();
        }
    }

    /// 根据“悬停或正在拖动”同步两个列表的滚动条展开目标；目标变化时 seq 自增触发新动画。
    pub(crate) fn sync_scrollbar_anim(&mut self) {
        for (ix, is_mods) in [true, false].into_iter().enumerate() {
            let expanded = self.scrollbar_expanded(is_mods);
            let state = &mut self.scrollbar_anim[ix];
            if state.expanded != expanded {
                state.expanded = expanded;
                state.seq = state.seq.wrapping_add(1);
            }
        }
    }

    pub(crate) fn scrollbar_anim_state(&self, is_mods: bool) -> ScrollbarAnim {
        self.scrollbar_anim[if is_mods { 0 } else { 1 }]
    }

    // ── 右侧封装包 / 数据区自绘滚动条（与模组/插件列表同一套展开与主题色样式） ──

    pub(crate) fn aux_scrollbar_expanded(&self, which: AuxScroll) -> bool {
        let hovered = match which {
            AuxScroll::Packages => self.scrollbar_hover_packages,
            AuxScroll::Data => self.scrollbar_hover_data,
        };
        hovered || self.aux_scrollbar_dragging(which)
    }

    pub(super) fn aux_scrollbar_dragging(&self, which: AuxScroll) -> bool {
        matches!(
            (&self.drag, which),
            (Some(DragKind::PackagesScrollbar), AuxScroll::Packages)
                | (Some(DragKind::DataScrollbar), AuxScroll::Data)
        )
    }

    pub(crate) fn set_aux_scrollbar_hover(
        &mut self,
        which: AuxScroll,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let slot = match which {
            AuxScroll::Packages => &mut self.scrollbar_hover_packages,
            AuxScroll::Data => &mut self.scrollbar_hover_data,
        };
        if *slot != hovered {
            *slot = hovered;
            self.sync_aux_scrollbar_anim();
            cx.notify();
        }
    }

    pub(crate) fn sync_aux_scrollbar_anim(&mut self) {
        for (ix, which) in [AuxScroll::Packages, AuxScroll::Data].into_iter().enumerate() {
            let expanded = self.aux_scrollbar_expanded(which);
            let state = &mut self.scrollbar_anim_aux[ix];
            if state.expanded != expanded {
                state.expanded = expanded;
                state.seq = state.seq.wrapping_add(1);
            }
        }
    }

    pub(crate) fn aux_scrollbar_anim_state(&self, which: AuxScroll) -> ScrollbarAnim {
        self.scrollbar_anim_aux[match which {
            AuxScroll::Packages => 0,
            AuxScroll::Data => 1,
        }]
    }

    /// 滚动条展开/收拢动画代数（测试用：每次目标切换递增）。
    pub fn scrollbar_anim_generation(&self, is_mods: bool) -> u64 {
        self.scrollbar_anim_state(is_mods).seq
    }

    /// 集成测试辅助：封装包 / 数据区滚动条是否已展开。
    pub fn aux_scrollbar_expanded_for_test(&self, packages: bool) -> bool {
        self.aux_scrollbar_expanded(if packages {
            AuxScroll::Packages
        } else {
            AuxScroll::Data
        })
    }

    /// 集成测试辅助：封装包 / 数据区滚动条动画代数。
    pub fn aux_scrollbar_anim_generation_for_test(&self, packages: bool) -> u64 {
        self.aux_scrollbar_anim_state(if packages {
            AuxScroll::Packages
        } else {
            AuxScroll::Data
        })
        .seq
    }
}
