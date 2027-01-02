//! `modlist.txt`：优先级、启停、分组符与无损行编辑。
//!
//! 语义（主文档 3.2 / 4.2）：
//! - 文件从上到下 = 优先级高 → 低；界面展示反转：按优先级升序 `1..N` 自上而下（低优先级在上、高优先级在下），
//!   Overwrite 固定最底部、无序号（[`OVERWRITE_NAME`] / [`OVERWRITE_PRIORITY`]）；
//! - `+` 启用、`-` 禁用、`*` 非托管（游戏本体/DLC：不可启停、不可移动、不可卸载）；
//! - 名称以 `_separator` 结尾为分组符；统一写 `-名称_separator`；`+/-` 对分组符不是折叠标志
//!   （分组符默认展开、折叠只是会话内界面状态，不写盘）；
//! - 注释头、空行与无法识别的行原样保留；只有被修改的条目行会重写；
//! - 新建分组符追加到最低优先级端（文件末尾）；移除行只删那一行，不删任何文件夹。

use std::fmt;

use crate::text::{TextError, TextFile};

/// 分组符名称后缀。
pub const SEPARATOR_SUFFIX: &str = "_separator";
/// Overwrite 虚拟行名称（不在 `modlist.txt` 中）。
pub const OVERWRITE_NAME: &str = "Overwrite";
/// Overwrite 虚拟行优先级（界面固定最底部、无序号）。
pub const OVERWRITE_PRIORITY: i32 = -1;

/// 条目状态（对应行首符号）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModState {
    /// `+`
    Enabled,
    /// `-`
    Disabled,
    /// `*`
    Unmanaged,
}

impl ModState {
    pub fn sign(self) -> char {
        match self {
            ModState::Enabled => '+',
            ModState::Disabled => '-',
            ModState::Unmanaged => '*',
        }
    }

    pub fn from_sign(c: char) -> Option<Self> {
        match c {
            '+' => Some(ModState::Enabled),
            '-' => Some(ModState::Disabled),
            '*' => Some(ModState::Unmanaged),
            _ => None,
        }
    }
}

/// 条目类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Mod,
    Separator,
    Unmanaged,
}

/// `modlist.txt` 中的一条有效条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModListEntry {
    pub name: String,
    pub state: ModState,
    pub kind: EntryKind,
}

impl ModListEntry {
    /// 该条目在文件中的原始行文本（不含行尾）。
    pub fn raw_line(&self) -> String {
        format!("{}{}", self.state.sign(), self.name)
    }
}

/// 统计信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModListStats {
    pub total: usize,
    pub enabled: usize,
    pub disabled: usize,
    pub separators: usize,
    pub unmanaged: usize,
}

/// 编辑错误（中文说明可直接展示给用户）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModListError {
    NotFound(String),
    IndexOutOfBounds(usize),
    UnmanagedNotEditable(String),
    SeparatorNotModifiable(String),
    InvalidName(String),
    DuplicateName(String),
    ReservedSuffix(String),
}

impl fmt::Display for ModListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModListError::NotFound(n) => write!(f, "模组列表中找不到条目“{n}”"),
            ModListError::IndexOutOfBounds(i) => write!(f, "模组列表条目序号越界：{i}"),
            ModListError::UnmanagedNotEditable(n) => {
                write!(f, "“{n}”是非托管条目（游戏本体/DLC），不可启停、移动或卸载")
            }
            ModListError::SeparatorNotModifiable(n) => {
                write!(f, "“{n}”是分组符，不支持该操作")
            }
            ModListError::InvalidName(r) => write!(f, "名称不合法：{r}"),
            ModListError::DuplicateName(n) => write!(f, "名称“{n}”已存在"),
            ModListError::ReservedSuffix(n) => {
                write!(f, "模组名称“{n}”不能以 {SEPARATOR_SUFFIX} 结尾（该后缀保留给分组符）")
            }
        }
    }
}

impl std::error::Error for ModListError {}

/// 无损 `modlist.txt` 模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModList {
    text: TextFile,
    entries: Vec<ModListEntry>,
    /// 每个条目对应的 `text` 行索引。
    line_of_entry: Vec<usize>,
}

impl ModList {
    /// 空列表。
    pub fn empty() -> Self {
        Self {
            text: TextFile::empty(),
            entries: Vec::new(),
            line_of_entry: Vec::new(),
        }
    }

    /// 从原始字节解析。
    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        Ok(Self::from_text_file(TextFile::parse(bytes)?))
    }

    /// 从 UTF-8 字符串解析（无 BOM）。
    pub fn from_str(text: &str) -> Self {
        Self::from_text_file(TextFile::from_str(text))
    }

    /// 从无损文本模型构造。
    pub fn from_text_file(text: TextFile) -> Self {
        let mut list = Self {
            text,
            entries: Vec::new(),
            line_of_entry: Vec::new(),
        };
        list.reparse();
        list
    }

    fn reparse(&mut self) {
        self.entries.clear();
        self.line_of_entry.clear();
        for (i, line) in self.text.lines().iter().enumerate() {
            if let Some((state, name)) = split_entry_line(&line.text) {
                let kind = classify_kind(name, state);
                self.entries.push(ModListEntry {
                    name: name.to_owned(),
                    state,
                    kind,
                });
                self.line_of_entry.push(i);
            }
        }
    }

    /// 导出无损文本模型。
    pub fn to_text_file(&self) -> TextFile {
        self.text.clone()
    }

    /// 编码回字节（未修改时与输入逐字节一致）。
    pub fn to_bytes(&self) -> Vec<u8> {
        self.text.to_bytes()
    }

    /// 所有条目（文件顺序：优先级高 → 低）。
    pub fn entries(&self) -> &[ModListEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get_index(&self, index: usize) -> Option<&ModListEntry> {
        self.entries.get(index)
    }

    /// 按名称精确查找条目序号（文件顺序）。
    pub fn position(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }

    pub fn get(&self, name: &str) -> Option<&ModListEntry> {
        self.position(name).and_then(|i| self.entries.get(i))
    }

    /// 界面展示顺序：反转为低优先级在上、高优先级在下（返回文件顺序的条目序号）。
    pub fn display_order(&self) -> Vec<usize> {
        (0..self.entries.len()).rev().collect()
    }

    /// 界面展示用的优先级编号（升序 1..N，1 = 最低优先级 = 文件最末条）。
    pub fn priority_of(&self, entry_index: usize) -> Option<usize> {
        if entry_index < self.entries.len() {
            Some(self.entries.len() - entry_index)
        } else {
            None
        }
    }

    /// 启用的普通模组名称，按优先级从低到高（启动计划映射顺序）。
    pub fn enabled_mods_low_to_high(&self) -> Vec<String> {
        self.entries
            .iter()
            .rev()
            .filter(|e| e.kind == EntryKind::Mod && e.state == ModState::Enabled)
            .map(|e| e.name.clone())
            .collect()
    }

    pub fn stats(&self) -> ModListStats {
        let mut s = ModListStats {
            total: self.entries.len(),
            ..Default::default()
        };
        for e in &self.entries {
            match e.kind {
                EntryKind::Separator => s.separators += 1,
                EntryKind::Unmanaged => s.unmanaged += 1,
                EntryKind::Mod => match e.state {
                    ModState::Enabled => s.enabled += 1,
                    ModState::Disabled => s.disabled += 1,
                    ModState::Unmanaged => s.unmanaged += 1,
                },
            }
        }
        s
    }

    /// 切换普通模组的启用状态（只改该行的 `+`/`-`，保留行尾）。
    /// 返回是否发生改变（本来已是目标状态返回 `Ok(false)`）。
    pub fn set_enabled(&mut self, index: usize, enabled: bool) -> Result<bool, ModListError> {
        let entry = self
            .entries
            .get(index)
            .cloned()
            .ok_or(ModListError::IndexOutOfBounds(index))?;
        match entry.kind {
            EntryKind::Unmanaged => return Err(ModListError::UnmanagedNotEditable(entry.name)),
            EntryKind::Separator => {
                return Err(ModListError::SeparatorNotModifiable(entry.name));
            }
            EntryKind::Mod => {}
        }
        let target = if enabled {
            ModState::Enabled
        } else {
            ModState::Disabled
        };
        if entry.state == target {
            return Ok(false);
        }
        let line_idx = self.line_of_entry[index];
        let raw = format!("{}{}", target.sign(), entry.name);
        self.text.replace_line_text(line_idx, raw);
        self.entries[index].state = target;
        Ok(true)
    }

    /// 按名称切换启用状态。
    pub fn set_enabled_by_name(&mut self, name: &str, enabled: bool) -> Result<bool, ModListError> {
        let idx = self
            .position(name)
            .ok_or_else(|| ModListError::NotFound(name.to_owned()))?;
        self.set_enabled(idx, enabled)
    }

    /// 新建分组符：名称自动补 `_separator`，按 `-名称_separator` 追加到最低优先级端（文件末尾）。
    /// 返回实际写入的完整名称。
    pub fn append_separator(&mut self, input: &str) -> Result<String, ModListError> {
        let name = normalize_separator_name(input)?;
        if self
            .entries
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(&name))
        {
            return Err(ModListError::DuplicateName(name));
        }
        let eol = self.text.default_ending();
        if let Some(last) = self.text.lines().last() {
            if last.ending.is_none() {
                self.text.ensure_final_newline(eol);
            }
        }
        let raw = format!("{}{}", ModState::Disabled.sign(), name);
        self.text.push_line(raw, Some(eol));
        self.reparse();
        Ok(name)
    }

    /// 新建空分组符并放到界面最底部（文件第一条目之前、Overwrite 之前）：不会收纳任何已有模组。
    pub fn append_empty_separator_at_ui_end(&mut self, input: &str) -> Result<String, ModListError> {
        let name = normalize_separator_name(input)?;
        if self
            .entries
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(&name))
        {
            return Err(ModListError::DuplicateName(name));
        }
        let eol = self.text.default_ending();
        if let Some(last) = self.text.lines().last() {
            if last.ending.is_none() {
                self.text.ensure_final_newline(eol);
            }
        }
        let raw = format!("{}{}", ModState::Disabled.sign(), name);
        let insert_at = self
            .line_of_entry
            .first()
            .copied()
            .unwrap_or_else(|| self.text.lines().len());
        self.text.insert_line(insert_at, raw, Some(eol));
        self.reparse();
        Ok(name)
    }

    /// 追加一个普通模组条目（安装封装包后使用）：插到最高优先级端（文件第一条目之前），
    /// 界面按优先级升序排列时即显示在列表最下方、Overwrite 之前；重名拒绝。
    pub fn append_mod(&mut self, name: &str, enabled: bool) -> Result<(), ModListError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(ModListError::InvalidName("模组名不能为空".to_owned()));
        }
        if trimmed
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\' || c == ':' || c == '*' || c == '?' || c == '"' || c == '<' || c == '>' || c == '|')
        {
            return Err(ModListError::InvalidName(format!("模组名包含非法字符：{name}")));
        }
        if self.entries.iter().any(|e| e.name.eq_ignore_ascii_case(trimmed)) {
            return Err(ModListError::DuplicateName(trimmed.to_owned()));
        }
        let eol = self.text.default_ending();
        if let Some(last) = self.text.lines().last() {
            if last.ending.is_none() {
                self.text.ensure_final_newline(eol);
            }
        }
        let raw = format!("{}{}", if enabled { '+' } else { '-' }, trimmed);
        // 文件顺序为高→低优先级，界面反向展示为低→高（Overwrite 固定在最末）。
        // 新模组排到界面最后一位 = 文件最高优先级端（第一条目之前）。
        let insert_at = self
            .line_of_entry
            .first()
            .copied()
            .unwrap_or_else(|| self.text.lines().len());
        self.text.insert_line(insert_at, raw, Some(eol));
        self.reparse();
        Ok(())
    }

    /// 移除条目所在行（普通模组或分组符；非托管拒绝）。只删这一行，不动任何文件夹。
    pub fn remove_entry(&mut self, index: usize) -> Result<ModListEntry, ModListError> {
        let entry = self
            .entries
            .get(index)
            .cloned()
            .ok_or(ModListError::IndexOutOfBounds(index))?;
        if entry.kind == EntryKind::Unmanaged {
            return Err(ModListError::UnmanagedNotEditable(entry.name));
        }
        let line_idx = self.line_of_entry[index];
        self.text.remove_line(line_idx);
        self.reparse();
        Ok(entry)
    }

    /// 重命名条目：
    /// - 普通模组：不能为空、不能含换行等控制字符、不能以 `_separator` 结尾、不能与其他条目重名；
    /// - 分组符：输入自动补 `_separator` 后缀，统一写 `-` 符号（标准格式约定）。
    /// 返回实际写入的名称。
    pub fn rename_entry(&mut self, index: usize, new_name: &str) -> Result<String, ModListError> {
        let entry = self
            .entries
            .get(index)
            .cloned()
            .ok_or(ModListError::IndexOutOfBounds(index))?;
        if entry.kind == EntryKind::Unmanaged {
            return Err(ModListError::UnmanagedNotEditable(entry.name));
        }
        let normalized = match entry.kind {
            EntryKind::Separator => normalize_separator_name(new_name)?,
            EntryKind::Mod | EntryKind::Unmanaged => {
                let n = new_name.trim();
                validate_plain_name(n)?;
                if n.ends_with(SEPARATOR_SUFFIX) {
                    return Err(ModListError::ReservedSuffix(n.to_owned()));
                }
                n.to_owned()
            }
        };
        if let Some(other) = self.entries.iter().enumerate().find(|(i, e)| {
            *i != index && e.name.eq_ignore_ascii_case(&normalized)
        }) {
            return Err(ModListError::DuplicateName(other.1.name.clone()));
        }
        let sign = match entry.kind {
            EntryKind::Separator => ModState::Disabled.sign(),
            _ => entry.state.sign(),
        };
        let line_idx = self.line_of_entry[index];
        self.text.replace_line_text(line_idx, format!("{sign}{normalized}"));
        self.reparse();
        Ok(normalized)
    }

    /// 移动条目：`from`/`to` 为文件顺序的条目序号（`to` 为移动后的目标序号）。
    /// - 非托管条目不可移动，且移动路径不能跨越非托管条目；
    /// - 只重排条目行在各自原有行槽中的内容，注释/空行位置保持不变。
    pub fn move_entry(&mut self, from: usize, to: usize) -> Result<usize, ModListError> {
        let len = self.entries.len();
        if from >= len {
            return Err(ModListError::IndexOutOfBounds(from));
        }
        let from_entry = &self.entries[from];
        if from_entry.kind == EntryKind::Unmanaged {
            return Err(ModListError::UnmanagedNotEditable(from_entry.name.clone()));
        }
        if len == 0 {
            return Err(ModListError::IndexOutOfBounds(to));
        }
        let mut to = to.min(len - 1);
        // 非托管条目把列表切成若干可移动区段；目标被钳制在 `from` 所在区段内。
        if to > from {
            if let Some(blocker) = self.entries[from + 1..=to]
                .iter()
                .position(|e| e.kind == EntryKind::Unmanaged)
            {
                to = from + blocker;
            }
        } else if to < from {
            if let Some(blocker) = self.entries[to..from]
                .iter()
                .rposition(|e| e.kind == EntryKind::Unmanaged)
            {
                to = to + blocker + 1;
            }
        }
        if from == to {
            return Ok(from);
        }
        let mut order: Vec<ModListEntry> = self.entries.clone();
        let moved = order.remove(from);
        order.insert(to, moved);
        for (slot, entry) in self.line_of_entry.iter().zip(order.iter()) {
            self.text.replace_line_text(*slot, entry.raw_line());
        }
        self.reparse();
        Ok(to)
    }

    /// 整组移动折叠分组：把分组符及其下方到下一个分组符之前的全部条目作为一块，
    /// 移动到目标显示下标位置（保持块内相对顺序；不允许块内含非托管条目）。
    pub fn move_separator_group(
        &mut self,
        separator_index: usize,
        target_display_index: usize,
    ) -> Result<bool, ModListError> {
        let len = self.entries.len();
        if separator_index >= len {
            return Err(ModListError::IndexOutOfBounds(separator_index));
        }
        if self.entries[separator_index].kind != EntryKind::Separator {
            return Ok(false);
        }
        let display: Vec<usize> = (0..len).rev().collect();
        let Some(block_start) = display.iter().position(|&i| i == separator_index) else {
            return Ok(false);
        };
        let mut block_len = 1usize;
        while block_start + block_len < len
            && self.entries[display[block_start + block_len]].kind != EntryKind::Separator
        {
            block_len += 1;
        }
        let block: Vec<usize> = display[block_start..block_start + block_len].to_vec();
        for &idx in &block {
            if self.entries[idx].kind == EntryKind::Unmanaged {
                return Err(ModListError::UnmanagedNotEditable(
                    self.entries[idx].name.clone(),
                ));
            }
        }
        let target = target_display_index.min(len - 1);
        if block.contains(&display[target]) {
            return Ok(false);
        }
        let mut display_after = display.clone();
        display_after.retain(|idx| !block.contains(idx));
        let insert_at = target.min(display_after.len());
        for (offset, &idx) in block.iter().enumerate() {
            let pos = (insert_at + offset).min(display_after.len());
            display_after.insert(pos, idx);
        }
        let desired: Vec<usize> = display_after.into_iter().rev().collect();
        let current: Vec<usize> = (0..len).collect();
        if desired == current {
            return Ok(false);
        }
        let old_entries = self.entries.clone();
        let reordered: Vec<ModListEntry> = desired
            .iter()
            .map(|&idx| old_entries[idx].clone())
            .collect();
        for (slot, entry) in self.line_of_entry.iter().zip(reordered.iter()) {
            self.text.replace_line_text(*slot, entry.raw_line());
        }
        self.reparse();
        Ok(true)
    }

    /// 按名称（不区分大小写、数字按数值比较）整理某分组符下方分组的普通模组显示顺序。
    /// 分组符位置、其他分组、非托管条目与注释/空行槽位保持不变。
    pub fn sort_group_mods_by_name(&mut self, separator_index: usize) -> Result<bool, ModListError> {
        let len = self.entries.len();
        if separator_index >= len {
            return Err(ModListError::IndexOutOfBounds(separator_index));
        }
        if self.entries[separator_index].kind != EntryKind::Separator {
            return Ok(false);
        }
        let display: Vec<usize> = (0..len).rev().collect();
        let Some(sep_pos) = display.iter().position(|&i| i == separator_index) else {
            return Ok(false);
        };
        let end = display[sep_pos + 1..]
            .iter()
            .position(|&i| self.entries[i].kind == EntryKind::Separator)
            .map(|offset| sep_pos + 1 + offset)
            .unwrap_or(len);
        let slots: Vec<usize> = display[sep_pos + 1..end]
            .iter()
            .copied()
            .filter(|&i| self.entries[i].kind == EntryKind::Mod)
            .collect();
        if slots.len() < 2 {
            return Ok(false);
        }
        let mut sorted: Vec<ModListEntry> = slots
            .iter()
            .map(|&i| self.entries[i].clone())
            .collect();
        sorted.sort_by(|a, b| natural_name_cmp(&a.name, &b.name));
        if slots
            .iter()
            .zip(sorted.iter())
            .all(|(&slot, entry)| self.entries[slot].name == entry.name)
        {
            return Ok(false);
        }
        let mut new_entries = self.entries.clone();
        for (&slot, entry) in slots.iter().zip(sorted.into_iter()) {
            new_entries[slot] = entry;
        }
        for (line_idx, entry) in self.line_of_entry.iter().zip(new_entries.iter()) {
            self.text.replace_line_text(*line_idx, entry.raw_line());
        }
        self.reparse();
        Ok(true)
    }

    /// 把 `moving` 中的多个条目视为一个整体，移动到 `target` 条目之前
    /// （均使用文件顺序索引；“之前”按界面展示语义理解，即界面显示在目标上方）。
    ///
    /// 选中条目在界面中的相对顺序保持不变；不允许跨越非托管条目，目标不能包含在
    /// `moving` 中。只重写条目行槽内容，注释与空行槽位不变。
    pub fn move_entries_before(
        &mut self,
        moving: &[usize],
        target: usize,
    ) -> Result<bool, ModListError> {
        let len = self.entries.len();
        if target >= len {
            return Err(ModListError::IndexOutOfBounds(target));
        }
        let mut indices: Vec<usize> = moving.to_vec();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return Ok(false);
        }
        for &idx in &indices {
            let entry = self
                .entries
                .get(idx)
                .ok_or(ModListError::IndexOutOfBounds(idx))?;
            if entry.kind == EntryKind::Unmanaged {
                return Err(ModListError::UnmanagedNotEditable(entry.name.clone()));
            }
        }
        if indices.binary_search(&target).is_ok() {
            return Ok(false);
        }
        if self.entries[target].kind == EntryKind::Unmanaged {
            return Err(ModListError::UnmanagedNotEditable(
                self.entries[target].name.clone(),
            ));
        }
        let lo = indices[0].min(target);
        let hi = indices[indices.len() - 1].max(target);
        if let Some(blocker) = self.entries[lo..=hi]
            .iter()
            .find(|e| e.kind == EntryKind::Unmanaged)
        {
            return Err(ModListError::UnmanagedNotEditable(blocker.name.clone()));
        }

        // 界面显示顺序 = 文件顺序反转。
        let mut display: Vec<usize> = (0..len).rev().collect();
        let block: Vec<usize> = indices.iter().rev().copied().collect();
        display.retain(|idx| indices.binary_search(idx).is_err());
        let Some(pos) = display.iter().position(|&idx| idx == target) else {
            return Ok(false);
        };
        for (offset, idx) in block.into_iter().enumerate() {
            display.insert(pos + offset, idx);
        }
        let desired: Vec<usize> = display.into_iter().rev().collect();
        let current: Vec<usize> = (0..len).collect();
        if desired == current {
            return Ok(false);
        }
        let old_entries = self.entries.clone();
        let reordered: Vec<ModListEntry> = desired
            .iter()
            .map(|&idx| old_entries[idx].clone())
            .collect();
        for (slot, entry) in self.line_of_entry.iter().zip(reordered.iter()) {
            self.text.replace_line_text(*slot, entry.raw_line());
        }
        self.reparse();
        Ok(true)
    }
}

fn natural_name_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let left: Vec<char> = a.chars().flat_map(|c| c.to_lowercase()).collect();
    let right: Vec<char> = b.chars().flat_map(|c| c.to_lowercase()).collect();
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if left[i].is_ascii_digit() && right[j].is_ascii_digit() {
            let si = i;
            while i < left.len() && left[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < right.len() && right[j].is_ascii_digit() {
                j += 1;
            }
            let la = &left[si..i];
            let lb = &right[sj..j];
            let ta = la.iter().skip_while(|&&c| c == '0').count();
            let tb = lb.iter().skip_while(|&&c| c == '0').count();
            let ord = ta
                .cmp(&tb)
                .then_with(|| la[la.len() - ta..].cmp(&lb[lb.len() - tb..]))
                .then_with(|| la.len().cmp(&lb.len()));
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        } else {
            if left[i] != right[j] {
                return left[i].cmp(&right[j]);
            }
            i += 1;
            j += 1;
        }
    }
    left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

fn classify_kind(name: &str, state: ModState) -> EntryKind {
    if state == ModState::Unmanaged {
        EntryKind::Unmanaged
    } else if name.ends_with(SEPARATOR_SUFFIX) {
        EntryKind::Separator
    } else {
        EntryKind::Mod
    }
}

fn split_entry_line(line: &str) -> Option<(ModState, &str)> {
    let mut chars = line.chars();
    let first = chars.next()?;
    let state = ModState::from_sign(first)?;
    let name = &line[first.len_utf8()..];
    if name.is_empty() {
        return None;
    }
    Some((state, name))
}

fn validate_plain_name(name: &str) -> Result<(), ModListError> {
    if name.is_empty() {
        return Err(ModListError::InvalidName("名称不能为空".to_owned()));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(ModListError::InvalidName(
            "名称不能包含换行或控制字符".to_owned(),
        ));
    }
    if name != name.trim() {
        return Err(ModListError::InvalidName(
            "名称首尾不能有空白字符".to_owned(),
        ));
    }
    Ok(())
}

/// 规范化分组符输入：去首尾空白、拒绝空/控制字符、自动补 `_separator`。
pub fn normalize_separator_name(input: &str) -> Result<String, ModListError> {
    let trimmed = input.trim();
    validate_plain_name(trimmed)?;
    if trimmed.ends_with(SEPARATOR_SUFFIX) {
        Ok(trimmed.to_owned())
    } else {
        Ok(format!("{trimmed}{SEPARATOR_SUFFIX}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# This file was automatically generated by Mod Organizer.\r\n\
[+Z-ModHigh]\r\n\
[+A-ModMid]\r\n\
[-B-ModDisabled]\r\n\
[-C-数据_separator]\r\n\
[+D-ModLow]\r\n\
[*DLC: Dawnguard]\r\n\
[*DLC: HearthFires]\r\n";

    fn sample() -> ModList {
        // 去掉示例里的方括号
        let raw = SAMPLE.replace('[', "").replace(']', "");
        ModList::from_str(&raw)
    }

    #[test]
    fn parse_counts_and_kinds() {
        let list = sample();
        assert_eq!(list.len(), 7);
        let s = list.stats();
        assert_eq!(s.total, 7);
        assert_eq!(s.enabled, 3);
        assert_eq!(s.disabled, 1);
        assert_eq!(s.separators, 1);
        assert_eq!(s.unmanaged, 2);
        assert_eq!(list.get("C-数据_separator").unwrap().kind, EntryKind::Separator);
        assert_eq!(list.get("DLC: Dawnguard").unwrap().kind, EntryKind::Unmanaged);
        assert_eq!(list.get("A-ModMid").unwrap().kind, EntryKind::Mod);
    }

    #[test]
    fn roundtrip_is_byte_exact() {
        let raw = SAMPLE.replace('[', "").replace(']', "");
        let list = ModList::parse(raw.as_bytes()).unwrap();
        assert_eq!(list.to_bytes(), raw.as_bytes());
    }

    #[test]
    fn file_order_is_high_to_low_and_display_is_reversed() {
        let list = sample();
        // 文件首行 = 最高优先级
        assert_eq!(list.get_index(0).unwrap().name, "Z-ModHigh");
        assert_eq!(list.priority_of(0), Some(7));
        // 界面 1..N 升序：文件末条 = 优先级 1
        assert_eq!(list.get_index(6).unwrap().name, "DLC: HearthFires");
        assert_eq!(list.priority_of(6), Some(1));
        let display = list.display_order();
        assert_eq!(display, vec![6, 5, 4, 3, 2, 1, 0]);
        assert_eq!(list.priority_of(7), None);
    }

    #[test]
    fn enabled_mods_low_to_high_skips_separators_unmanaged_and_disabled() {
        let list = sample();
        assert_eq!(
            list.enabled_mods_low_to_high(),
            vec!["D-ModLow".to_owned(), "A-ModMid".to_owned(), "Z-ModHigh".to_owned()]
        );
    }

    #[test]
    fn overwrite_constants_match_spec() {
        assert_eq!(OVERWRITE_NAME, "Overwrite");
        assert_eq!(OVERWRITE_PRIORITY, -1);
    }

    #[test]
    fn toggle_mod_flips_only_sign_and_preserves_rest() {
        let mut list = sample();
        let idx = list.position("A-ModMid").unwrap();
        assert!(list.set_enabled(idx, false).unwrap());
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert!(out.contains("\r\n-A-ModMid\r\n"));
        assert!(out.contains("\r\n+Z-ModHigh\r\n"));
        // 再次禁用为幂等
        assert!(!list.set_enabled(idx, false).unwrap());
        assert!(list.set_enabled(idx, true).unwrap());
        assert!(out.starts_with("# This file was automatically generated by Mod Organizer.\r\n"));
        assert_eq!(list.stats().enabled, 3);
        assert_eq!(list.stats().disabled, 1);
    }

    #[test]
    fn toggle_by_name_and_missing_name_error() {
        let mut list = sample();
        assert!(list.set_enabled_by_name("B-ModDisabled", true).unwrap());
        assert_eq!(list.get("B-ModDisabled").unwrap().state, ModState::Enabled);
        let err = list.set_enabled_by_name("不存在", false).unwrap_err();
        assert_eq!(err, ModListError::NotFound("不存在".to_owned()));
        assert!(err.to_string().contains("找不到"));
    }

    #[test]
    fn unmanaged_refuses_toggle_move_remove_rename() {
        let mut list = sample();
        let idx = list.position("DLC: Dawnguard").unwrap();
        for res in [
            list.set_enabled(idx, false).map(|_| ()),
            list.remove_entry(idx).map(|_| ()),
            list.rename_entry(idx, "改名").map(|_| ()),
            list.move_entry(idx, 0).map(|_| ()),
        ] {
            let err = res.unwrap_err();
            assert!(matches!(err, ModListError::UnmanagedNotEditable(_)));
            assert!(err.to_string().contains("非托管"));
        }
        assert!(list.get("DLC: Dawnguard").is_some());
    }

    #[test]
    fn moving_mod_clamps_at_unmanaged_boundary() {
        let mut list = sample();
        let low = list.position("D-ModLow").unwrap(); // 索引 4，其后就是非托管
        // 请求越过非托管：钳制在区段边界（原地不动）
        assert_eq!(list.move_entry(low, 6).unwrap(), 4);
        assert_eq!(list.get_index(5).unwrap().name, "DLC: Dawnguard");
        // 最高优先级条目拖到最底：只能停在最后一个非托管之前的槽位
        assert_eq!(list.move_entry(0, 6).unwrap(), 4);
        let names: Vec<&str> = list.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "A-ModMid",
                "B-ModDisabled",
                "C-数据_separator",
                "D-ModLow",
                "Z-ModHigh",
                "DLC: Dawnguard",
                "DLC: HearthFires"
            ]
        );
    }

    #[test]
    fn append_empty_separator_at_ui_end_does_not_capture_mods() {
        let mut list = ModList::from_str("# header\r\n+High\r\n+Low\r\n-Sep_separator\r\n-Extra\r\n");
        list.append_empty_separator_at_ui_end("Empty").unwrap();
        let display: Vec<&str> = list
            .display_order()
            .into_iter()
            .map(|i| list.get_index(i).unwrap().name.as_str())
            .collect();
        assert_eq!(
            display,
            vec!["Extra", "Sep_separator", "Low", "High", "Empty_separator"]
        );
        // 新分组符在最末，不插入任何已有模组到其下方。
        assert_eq!(list.display_order().last().copied(), list.position("Empty_separator"));
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert!(out.starts_with("# header\r\n-Empty_separator\r\n+High\r\n"));
    }

    #[test]
    fn move_separator_group_moves_separator_and_children_together() {
        let mut list =
            ModList::from_str("+A\r\n+B\r\n-SepA_separator\r\n+C\r\n+E\r\n-SepB_separator\r\n+D\r\n");
        let sep_b = list.position("SepB_separator").unwrap();
        // 显示：[D, SepB, E, C, SepA, B, A]；把 SepB 整组移到最顶（D 的位置）。
        assert!(list.move_separator_group(sep_b, 0).unwrap());
        let display: Vec<&str> = list
            .display_order()
            .into_iter()
            .map(|i| list.get_index(i).unwrap().name.as_str())
            .collect();
        assert_eq!(
            display,
            vec!["SepB_separator", "E", "C", "D", "SepA_separator", "B", "A"]
        );
        // 拖到自身块内：不改变顺序。
        let sep_b = list.position("SepB_separator").unwrap();
        assert!(!list.move_separator_group(sep_b, 1).unwrap());
    }

    #[test]
    fn sort_group_mods_by_name_uses_natural_order_and_keeps_layout() {
        let raw = "# header\r\n+Alpha\r\n+mod10\r\n+Mod2\r\n+Zed\r\n-Sep_separator\r\n+Other\r\n-Mod1\r\n";
        let mut list = ModList::from_str(raw);
        let sep = list.position("Sep_separator").unwrap();
        assert!(list.sort_group_mods_by_name(sep).unwrap());
        let display: Vec<String> = list
            .display_order()
            .into_iter()
            .map(|i| list.get_index(i).unwrap().name.clone())
            .collect();
        assert_eq!(
            display,
            vec!["Mod1", "Other", "Sep_separator", "Alpha", "Mod2", "mod10", "Zed"]
        );
        // 顶部注释保持原位；再次排序无变化。
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert!(out.starts_with("# header\r\n"));
        let sep = list.position("Sep_separator").unwrap();
        assert!(!list.sort_group_mods_by_name(sep).unwrap());
    }

    #[test]
    fn move_entries_before_keeps_relative_order_and_respects_unmanaged() {
        let mut list = sample();
        // 文件索引 0 = Z-ModHigh（界面最底），1 = A-ModMid；目标 4 = D-ModLow（界面中部）。
        assert!(list.move_entries_before(&[0, 1], 4).unwrap());
        let names: Vec<&str> = list
            .display_order()
            .into_iter()
            .map(|i| list.get_index(i).unwrap().name.as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "DLC: HearthFires",
                "DLC: Dawnguard",
                "A-ModMid",
                "Z-ModHigh",
                "D-ModLow",
                "C-数据_separator",
                "B-ModDisabled",
            ]
        );
        // 目标在所选集合内：视为无变化。
        assert!(!list.move_entries_before(&[0, 1], 0).unwrap());
        // 跨过非托管条目：拒绝。
        let err = list.move_entries_before(&[0], 6).unwrap_err();
        assert!(matches!(err, ModListError::UnmanagedNotEditable(_)));
        // 移动后原列表可再次移动，条目总数不变。
        assert_eq!(list.len(), 7);
    }

    #[test]
    fn separator_refuses_toggle_but_can_rename_and_remove() {
        let mut list = sample();
        let idx = list.position("C-数据_separator").unwrap();
        let err = list.set_enabled(idx, true).unwrap_err();
        assert!(matches!(err, ModListError::SeparatorNotModifiable(_)));
        let renamed = list.rename_entry(idx, "新分组").unwrap();
        assert_eq!(renamed, "新分组_separator");
        assert!(list.get("新分组_separator").is_some());
        assert!(list.position("C-数据_separator").is_none());
        // 统一写 '-' 符号，兼容标准格式
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert!(out.contains("\r\n-新分组_separator\r\n"));
        let removed = list.remove_entry(list.position("新分组_separator").unwrap()).unwrap();
        assert_eq!(removed.name, "新分组_separator");
        assert_eq!(list.len(), 6);
    }

    #[test]
    fn append_separator_normalizes_and_appends_lowest_priority() {
        let mut list = ModList::from_str("+A\r\n+B\r\n");
        assert_eq!(list.append_separator("前置").unwrap(), "前置_separator");
        assert_eq!(list.append_separator("已有_separator").unwrap(), "已有_separator");
        assert_eq!(list.len(), 4);
        assert_eq!(list.get_index(2).unwrap().name, "前置_separator");
        assert_eq!(list.get_index(2).unwrap().state, ModState::Disabled);
        assert_eq!(list.get_index(3).unwrap().name, "已有_separator");
        // 新建分组符位于最低优先级端 = 界面第 1 位
        assert_eq!(list.priority_of(2), Some(2));
        assert_eq!(list.to_bytes(), b"+A\r\n+B\r\n-\xe5\x89\x8d\xe7\xbd\xae_separator\r\n-\xe5\xb7\xb2\xe6\x9c\x89_separator\r\n");
    }

    #[test]
    fn append_mod_puts_new_mod_at_highest_priority_so_ui_lists_it_last() {
        let mut list = ModList::from_str("# header\r\n+High\r\n-Low\r\n*DLC.esm\r\n");
        list.append_mod("BrandNew", true).unwrap();
        let idx = list.position("BrandNew").unwrap();
        // 文件第一条目（最高优先级）→ 界面反向展示为最后一位，Overwrite 之前。
        assert_eq!(idx, 0);
        assert_eq!(list.priority_of(idx), Some(4));
        assert_eq!(*list.display_order().last().unwrap(), idx);
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert!(out.starts_with("# header\r\n+BrandNew\r\n+High\r\n"));
        assert!(matches!(list.append_mod("High", true), Err(ModListError::DuplicateName(_))));
    }

    #[test]
    fn append_separator_rejects_empty_control_and_duplicates() {
        let mut list = ModList::from_str("+A\r\n-已有_separator\r\n");
        assert!(matches!(list.append_separator("   "), Err(ModListError::InvalidName(_))));
        assert!(matches!(list.append_separator("a\nb"), Err(ModListError::InvalidName(_))));
        assert!(matches!(
            list.append_separator("已有"),
            Err(ModListError::DuplicateName(_))
        ));
    }

    #[test]
    fn append_separator_to_file_without_final_newline_keeps_clean_lines() {
        let mut list = ModList::from_str("+A\r\n+B");
        list.append_separator("X").unwrap();
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert_eq!(out, "+A\r\n+B\r\n-X_separator\r\n");
    }

    #[test]
    fn rename_mod_validation_rules() {
        let mut list = sample();
        let idx = list.position("A-ModMid").unwrap();
        assert!(matches!(list.rename_entry(idx, "  "), Err(ModListError::InvalidName(_))));
        assert!(matches!(list.rename_entry(idx, "x\ny"), Err(ModListError::InvalidName(_))));
        assert!(matches!(list.rename_entry(idx, "尾巴_separator"), Err(ModListError::ReservedSuffix(_))));
        assert!(matches!(list.rename_entry(idx, "Z-ModHigh"), Err(ModListError::DuplicateName(_))));
        let new_name = list.rename_entry(idx, "  新模组名  ").unwrap();
        assert_eq!(new_name, "新模组名");
        assert!(list.get("新模组名").is_some());
        assert_eq!(list.get("新模组名").unwrap().state, ModState::Enabled);
    }

    #[test]
    fn rename_separator_requires_suffix_automatically() {
        let mut list = sample();
        let idx = list.position("C-数据_separator").unwrap();
        let n = list.rename_entry(idx, "人物_separator").unwrap();
        assert_eq!(n, "人物_separator");
    }

    #[test]
    fn move_entry_within_mods_reorders_and_keeps_comments() {
        let raw = "# header\r\n+A\r\n# middle note\r\n+B\r\n+C\r\n-D_separator\r\n";
        let mut list = ModList::from_str(raw);
        // 把 A（索引 0，最高优先级）移到索引 2（最低优先级端，仍在分组符前）
        let new_idx = list.move_entry(0, 2).unwrap();
        assert_eq!(new_idx, 2);
        let names: Vec<&str> = list.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["B", "C", "A", "D_separator"]);
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert_eq!(out, "# header\r\n+B\r\n# middle note\r\n+C\r\n+A\r\n-D_separator\r\n");
        // 反向移动
        let back = list.move_entry(2, 0).unwrap();
        assert_eq!(back, 0);
        let names2: Vec<&str> = list.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names2, vec!["A", "B", "C", "D_separator"]);
    }

    #[test]
    fn move_entry_to_same_or_out_of_range_clamps() {
        let mut list = sample();
        let idx = list.position("Z-ModHigh").unwrap();
        assert_eq!(list.move_entry(idx, idx).unwrap(), idx);
        let last_movable = list.position("D-ModLow").unwrap();
        assert_eq!(list.move_entry(idx, 999).unwrap(), last_movable);
        let names: Vec<&str> = list.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["A-ModMid", "B-ModDisabled", "C-数据_separator", "D-ModLow", "Z-ModHigh", "DLC: Dawnguard", "DLC: HearthFires"]);
    }

    #[test]
    fn unknown_lines_comments_and_blank_lines_survive_edits() {
        let raw = "# comment\r\n\r\n?garbage line\r\n+A\r\n\r\n+B\r\n";
        let mut list = ModList::from_str(raw);
        assert_eq!(list.len(), 2);
        let idx = list.position("A").unwrap();
        list.set_enabled(idx, false).unwrap();
        list.move_entry(0, 1).unwrap();
        let out = String::from_utf8(list.to_bytes()).unwrap();
        assert!(out.starts_with("# comment\r\n\r\n?garbage line\r\n"));
        assert!(out.contains("\r\n\r\n"));
        assert!(out.ends_with("\r\n"));
        assert_eq!(out.matches("?garbage line").count(), 1);
    }

    #[test]
    fn empty_and_no_entries_documents() {
        let list = ModList::parse(b"").unwrap();
        assert!(list.is_empty());
        assert_eq!(list.stats(), ModListStats::default());
        assert_eq!(list.to_bytes(), b"");
        let comments_only = ModList::from_str("# only comment\r\n");
        assert!(comments_only.is_empty());
        assert_eq!(comments_only.to_bytes(), b"# only comment\r\n");
    }

    #[test]
    fn bom_and_lf_endings_are_preserved_through_edit() {
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice(b"+A\n+B\n");
        let mut list = ModList::parse(&raw).unwrap();
        list.set_enabled(0, false).unwrap();
        let out = list.to_bytes();
        assert_eq!(&out[..3], &[0xEF, 0xBB, 0xBF]);
        assert_eq!(&out[3..], b"-A\n+B\n");
    }

    #[test]
    fn separator_with_plus_sign_is_still_separator_not_fold_flag() {
        let mut list = ModList::from_str("+名称_separator\r\n+A\r\n");
        let e = list.get_index(0).unwrap();
        assert_eq!(e.kind, EntryKind::Separator);
        // 分组符不是普通模组，不能当启停开关
        assert!(matches!(list.set_enabled(0, false), Err(ModListError::SeparatorNotModifiable(_))));
        // 不会被当作启用模组进入启动计划
        assert_eq!(list.enabled_mods_low_to_high(), vec!["A".to_owned()]);
    }
}