//! 播放队列：维护原顺序与当前播放顺序、循环模式和当前播放位置。
//!
//! F1 起队列支持：
//! - 双队列：`base` 保存原始顺序，`order` 是当前播放顺序（开启随机时打乱）；
//! - 循环模式：关（播完即停）/ 列表循环 / 单曲循环；
//! - 队列增删改：下一首插入、队尾追加、移除、清空、上移/下移；
//! - 当前曲目用 `position` 表示在 `order` 中的位置，允许同一首歌重复排队。

use serde::{Deserialize, Serialize};

/// 播放队列的循环模式。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    /// 关：播完队列末尾后停止。
    Off,
    /// 列表循环：播完队列末尾后回到第一首。
    #[default]
    All,
    /// 单曲循环：当前曲自然播完后重播，手动切歌仍正常切换。
    One,
}

impl RepeatMode {
    /// 播放条按钮点击后的下一态：关 → 列表 → 单曲 → 关。
    pub fn cycle(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "循环关闭",
            RepeatMode::All => "列表循环",
            RepeatMode::One => "单曲循环",
        }
    }
}

/// 从队列移除一项后的结果，供 UI 决定是否需要切歌。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoveOutcome {
    /// 被移除的是否是当前曲目。
    pub removed_current: bool,
    /// 移除后新的当前位置（仅当移除的是当前曲目时有意义）。
    pub next_position: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayQueue {
    /// 原始顺序（关闭随机后恢复的队列）。
    base: Vec<usize>,
    /// 当前播放顺序；未开启随机时等于 `base`。
    order: Vec<usize>,
    /// 当前曲目在 `order` 中的位置。
    position: Option<usize>,
    shuffle: bool,
    repeat: RepeatMode,
}

impl PlayQueue {
    pub fn new(order: Vec<usize>) -> Self {
        Self {
            base: order.clone(),
            order,
            position: None,
            shuffle: false,
            repeat: RepeatMode::default(),
        }
    }

    /// 从持久化数据恢复队列；`active` 仅在随机开启时有效。
    pub fn restore(
        base: Vec<usize>,
        active: Option<Vec<usize>>,
        position: Option<usize>,
        shuffle: bool,
        repeat: RepeatMode,
    ) -> Self {
        let order = if shuffle {
            active.filter(|items| !items.is_empty()).unwrap_or_else(|| base.clone())
        } else {
            base.clone()
        };
        let shuffle = shuffle && order != base;
        let position = position.filter(|&pos| pos < order.len());
        Self {
            base,
            order,
            position,
            shuffle,
            repeat,
        }
    }

    /// 以某个列表作为新队列并立即定位到被点击的曲目。
    ///
    /// - 随机关闭：队列顺序等于列表顺序，位置就是点击曲目在列表中的位置；
    /// - 随机开启：点击曲目放在当前位置 0，其余曲目随机排到它后面。
    pub fn from_list_clicked(
        list: Vec<usize>,
        clicked: usize,
        shuffle: bool,
        repeat: RepeatMode,
    ) -> Self {
        if let Some(clicked_pos) = list.iter().position(|&item| item == clicked) {
            if shuffle {
                let mut rest = list.clone();
                rest.remove(clicked_pos);
                let mut rng = SimpleRng::seed_from_current();
                rng.shuffle(&mut rest);
                let mut order = Vec::with_capacity(list.len());
                order.push(clicked);
                order.extend(rest);
                Self {
                    base: list,
                    order,
                    position: Some(0),
                    shuffle: true,
                    repeat,
                }
            } else {
                Self {
                    base: list.clone(),
                    order: list,
                    position: Some(clicked_pos),
                    shuffle: false,
                    repeat,
                }
            }
        } else {
            let mut queue = Self::new(list);
            queue.repeat = repeat;
            queue.shuffle = shuffle;
            if shuffle {
                queue.shuffle_in_place();
            }
            queue
        }
    }

    #[allow(dead_code)]
    pub fn replace_items(&mut self, order: Vec<usize>) {
        self.base = order.clone();
        self.order = order;
        self.position = None;
        self.shuffle = false;
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// 当前播放顺序（队列页面展示与持久化）。
    pub fn items(&self) -> &[usize] {
        &self.order
    }

    /// 原始顺序（关闭随机后恢复的顺序）。
    pub fn base_items(&self) -> &[usize] {
        &self.base
    }

    pub fn position(&self) -> Option<usize> {
        self.position
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat_mode(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat = self.repeat.cycle();
        self.repeat
    }

    /// 标记当前播放位置；越界返回 false。
    pub fn set_position(&mut self, position: usize) -> bool {
        if position < self.order.len() {
            self.position = Some(position);
            true
        } else {
            false
        }
    }

    pub fn current(&self) -> Option<usize> {
        self.position.and_then(|position| self.order.get(position).copied())
    }

    /// 在当前播放顺序中定位某一首（首次出现）；不在队列中则返回 false。
    #[allow(dead_code)]
    pub fn start(&mut self, track_index: usize) -> bool {
        match self.order.iter().position(|&item| item == track_index) {
            Some(position) => {
                self.position = Some(position);
                true
            }
            None => false,
        }
    }

    /// 队列第一首（未开始播放时按播放键使用）。
    #[allow(dead_code)]
    pub fn first(&self) -> Option<usize> {
        self.order.first().copied()
    }

    /// 下一首位置（用于手动“下一首”按钮）：只有列表循环才在末尾回绕。
    pub fn next_position(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        match self.position {
            None => Some(0),
            Some(position) if position + 1 < self.order.len() => Some(position + 1),
            Some(_) => match self.repeat {
                RepeatMode::All => Some(0),
                RepeatMode::Off | RepeatMode::One => None,
            },
        }
    }

    /// 上一首位置（用于手动“上一首”按钮）：只有列表循环才在开头回绕。
    pub fn previous_position(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        match self.position {
            None => Some(0),
            Some(position) if position > 0 => Some(position - 1),
            Some(_) => match self.repeat {
                RepeatMode::All => Some(self.order.len() - 1),
                RepeatMode::Off | RepeatMode::One => None,
            },
        }
    }

    /// 自然播完当前曲后的下一首位置：单曲循环返回当前位置，关/列表按顺序前进。
    pub fn next_after_end_position(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        match self.repeat {
            RepeatMode::One => self.position.or(Some(0)),
            RepeatMode::Off | RepeatMode::All => match self.position {
                None => Some(0),
                Some(position) if position + 1 < self.order.len() => Some(position + 1),
                Some(_) if self.repeat == RepeatMode::All => Some(0),
                Some(_) => None,
            },
        }
    }

    /// 下一首的曲目索引（不修改当前位置），保留给旧调用与测试使用。
    #[allow(dead_code)]
    pub fn peek_next(&self) -> Option<usize> {
        self.next_position().and_then(|position| self.order.get(position).copied())
    }

    /// 上一首的曲目索引（不修改当前位置）。
    #[allow(dead_code)]
    pub fn peek_previous(&self) -> Option<usize> {
        self.previous_position()
            .and_then(|position| self.order.get(position).copied())
    }

    /// 切换随机模式；切换时保持当前曲目不变。
    pub fn set_shuffle(&mut self, enabled: bool) -> bool {
        if self.shuffle == enabled {
            return self.shuffle;
        }
        if enabled {
            let current = self.current();
            let mut rest: Vec<usize> = match self.position {
                Some(position) => {
                    let mut items = self.order.clone();
                    items.remove(position);
                    items
                }
                None => self.order.clone(),
            };
            let mut rng = SimpleRng::seed_from_current();
            rng.shuffle(&mut rest);
            let mut order = Vec::with_capacity(self.order.len());
            if let Some(current) = current {
                order.push(current);
                self.position = Some(0);
            } else {
                self.position = None;
            }
            order.extend(rest);
            self.order = order;
            self.shuffle = true;
        } else {
            let current = self.current();
            self.order = self.base.clone();
            self.position = current.and_then(|item| self.order.iter().position(|&x| x == item));
            self.shuffle = false;
        }
        self.shuffle
    }

    fn shuffle_in_place(&mut self) {
        let current = self.current();
        if let Some(position) = self.position {
            let mut rest = self.order.clone();
            rest.remove(position);
            let mut rng = SimpleRng::seed_from_current();
            rng.shuffle(&mut rest);
            let mut order = Vec::with_capacity(self.order.len());
            if let Some(current) = current {
                order.push(current);
            }
            order.extend(rest);
            self.order = order;
            self.position = Some(0);
        } else {
            let mut rng = SimpleRng::seed_from_current();
            rng.shuffle(&mut self.order);
        }
    }

    /// 随机播放整个列表：打乱顺序并从第一首开始（位置仍为 None，由调用方定位到 0）。
    pub fn shuffle_all(&mut self) {
        self.shuffle = true;
        self.order = self.base.clone();
        self.position = None;
        let mut rng = SimpleRng::seed_from_current();
        rng.shuffle(&mut self.order);
    }

    /// 插到当前曲目之后作为“下一首播放”。返回插入位置。
    ///
    /// 当前没有曲目（位置为空）时插到最前面；队列为空时新建只含该曲的队列。
    /// 未开启随机时 `base` 与 `order` 同步插入，保证关闭随机后仍保留“下一首”位置。
    pub fn insert_next(&mut self, track_index: usize) -> usize {
        match self.position {
            Some(position) => {
                let insert_at = position + 1;
                self.order.insert(insert_at, track_index);
                if self.shuffle {
                    self.base.push(track_index);
                } else {
                    self.base.insert(insert_at, track_index);
                }
                insert_at
            }
            None => {
                self.order.insert(0, track_index);
                if self.shuffle {
                    self.base.push(track_index);
                } else {
                    self.base.insert(0, track_index);
                }
                0
            }
        }
    }

    /// 追加到队尾。返回新位置。
    #[allow(dead_code)]
    pub fn append(&mut self, track_index: usize) -> usize {
        self.order.push(track_index);
        self.base.push(track_index);
        self.order.len() - 1
    }

    /// 移除指定位置的曲目，并维护当前位置。
    pub fn remove_at(&mut self, position: usize) -> Option<RemoveOutcome> {
        if position >= self.order.len() {
            return None;
        }
        let removed_track = self.order.remove(position);
        if let Some(base_pos) = self.base.iter().position(|&item| item == removed_track) {
            self.base.remove(base_pos);
        }
        let (removed_current, next_position) = match self.position {
            Some(current) if current == position => {
                self.position = if self.order.is_empty() {
                    None
                } else if position < self.order.len() {
                    Some(position)
                } else {
                    None
                };
                (true, self.position)
            }
            Some(current) if position < current => {
                self.position = Some(current - 1);
                (false, self.position)
            }
            other => {
                self.position = other;
                (false, self.position)
            }
        };
        Some(RemoveOutcome {
            removed_current,
            next_position,
        })
    }

    /// 清空队列（保留循环/随机偏好设置）。
    pub fn clear(&mut self) {
        self.base.clear();
        self.order.clear();
        self.position = None;
    }

    /// 把 `from` 位置的曲目移动到 `to` 位置；当前位置跟随曲目移动。
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.order.len() || to >= self.order.len() || from == to {
            return false;
        }
        self.order.swap(from, to);
        if !self.shuffle {
            self.base = self.order.clone();
        }
        if let Some(current) = self.position {
            self.position = if current == from {
                Some(to)
            } else if current == to {
                Some(from)
            } else {
                Some(current)
            };
        }
        true
    }

    pub fn move_up(&mut self, position: usize) -> bool {
        position > 0 && self.move_item(position, position - 1)
    }

    pub fn move_down(&mut self, position: usize) -> bool {
        position + 1 < self.order.len() && self.move_item(position, position + 1)
    }
}

/// 轻量伪随机数发生器，避免为队列随机引入额外依赖。
struct SimpleRng(u64);

impl SimpleRng {
    fn seed_from_current() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        let tid = std::thread::current().id();
        let hash = format!("{tid:?}").bytes().fold(0u64, |acc, b| acc.wrapping_mul(131).wrapping_add(b as u64));
        Self(nanos ^ (hash << 1) | 1)
    }

    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_navigates_and_wraps_in_list_repeat() {
        let mut queue = PlayQueue::new(vec![10, 20, 30]);
        assert_eq!(queue.repeat_mode(), RepeatMode::All);
        assert_eq!(queue.first(), Some(10));
        assert_eq!(queue.current(), None);
        assert_eq!(queue.peek_next(), Some(10));
        assert_eq!(queue.peek_previous(), Some(10));

        assert!(queue.start(20));
        assert_eq!(queue.current(), Some(20));
        assert_eq!(queue.peek_next(), Some(30));
        assert_eq!(queue.peek_previous(), Some(10));

        assert!(queue.start(30));
        assert_eq!(queue.peek_next(), Some(10));
        assert_eq!(queue.peek_previous(), Some(20));

        assert!(queue.start(10));
        assert_eq!(queue.peek_previous(), Some(30));

        assert!(!queue.start(99), "不在队列中的索引不应改变当前位置");
        assert_eq!(queue.current(), Some(10));
    }

    #[test]
    fn repeat_off_stops_at_edges_and_repeat_one_repeats_on_end_only() {
        let mut queue = PlayQueue::new(vec![1, 2, 3]);
        queue.set_repeat(RepeatMode::Off);
        queue.start(3);
        assert_eq!(queue.next_position(), None);
        assert_eq!(queue.peek_next(), None);
        assert_eq!(queue.next_after_end_position(), None);
        queue.start(1);
        assert_eq!(queue.previous_position(), None);

        queue.set_repeat(RepeatMode::One);
        queue.start(2);
        assert_eq!(queue.next_after_end_position(), Some(1));
        assert_eq!(queue.next_position(), Some(2), "单曲循环下手动下一首仍切歌");
        queue.start(3);
        assert_eq!(queue.next_after_end_position(), Some(2));
        assert_eq!(queue.next_position(), None, "单曲循环不列表回绕");
    }

    #[test]
    fn shuffle_keeps_current_and_restores_base_order() {
        let mut queue = PlayQueue::new(vec![0, 1, 2, 3, 4, 5]);
        queue.start(2);
        let current = queue.current();
        queue.set_shuffle(true);
        assert!(queue.shuffle());
        assert_eq!(queue.current(), current, "开启随机不打断当前曲目");
        assert_eq!(queue.position(), Some(0));
        assert_eq!(queue.len(), 6);
        let mut sorted = queue.items().to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3, 4, 5], "随机不应丢歌或重复");
        assert_ne!(queue.items(), queue.base_items());

        let shuffled_pos = queue.next_position().unwrap();
        queue.set_position(shuffled_pos);
        let before_off_current = queue.current();
        queue.set_shuffle(false);
        assert!(!queue.shuffle());
        assert_eq!(queue.items(), &[0, 1, 2, 3, 4, 5]);
        assert_eq!(queue.current(), before_off_current, "关闭随机保持当前曲目不变");
    }

    #[test]
    fn from_list_clicked_with_shuffle_puts_clicked_first() {
        let queue = PlayQueue::from_list_clicked(vec![0, 1, 2, 3, 4], 3, true, RepeatMode::All);
        assert_eq!(queue.position(), Some(0));
        assert_eq!(queue.current(), Some(3));
        assert_eq!(queue.items()[0], 3);
        let mut sorted = queue.items().to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3, 4]);
        assert_eq!(queue.base_items(), &[0, 1, 2, 3, 4]);
    }

    #[test]
    fn insert_next_append_remove_and_move() {
        let mut queue = PlayQueue::new(vec![0, 1, 2]);
        queue.start(0);
        assert_eq!(queue.insert_next(9), 1);
        assert_eq!(queue.items(), &[0, 9, 1, 2]);
        assert_eq!(queue.base_items(), &[0, 9, 1, 2], "未开启随机时原顺序同步插入");
        assert_eq!(queue.append(8), 4);
        assert_eq!(queue.items(), &[0, 9, 1, 2, 8]);
        assert_eq!(queue.base_items(), &[0, 9, 1, 2, 8]);

        assert!(queue.move_down(0));
        assert_eq!(queue.items(), &[9, 0, 1, 2, 8]);
        assert_eq!(queue.position(), Some(1), "当前位置跟随曲目移动");

        assert!(queue.move_up(1));
        assert_eq!(queue.items(), &[0, 9, 1, 2, 8]);

        let removed = queue.remove_at(0).unwrap();
        assert!(removed.removed_current);
        assert_eq!(removed.next_position, Some(0));
        assert_eq!(queue.current(), Some(9));
        assert_eq!(queue.items(), &[9, 1, 2, 8]);

        queue.remove_at(0);
        assert_eq!(queue.current(), Some(1));
        queue.clear();
        assert!(queue.is_empty());
        assert_eq!(queue.position(), None);
    }

    #[test]
    fn insert_next_under_shuffle_keeps_base_and_restore_order() {
        let mut queue = PlayQueue::new(vec![0, 1, 2, 3]);
        queue.start(2); // current = 2
        queue.set_shuffle(true);
        let current_pos = queue.position().unwrap();
        let insert_at = queue.insert_next(9);
        assert_eq!(insert_at, current_pos + 1);
        assert_eq!(queue.current(), Some(2));
        assert_eq!(queue.items()[insert_at], 9);
        assert_eq!(queue.base_items(), &[0, 1, 2, 3, 9], "新增曲目进入原顺序末尾");
        assert_eq!(queue.len(), 5);

        queue.set_shuffle(false);
        assert_eq!(queue.items(), &[0, 1, 2, 3, 9]);
        assert_eq!(queue.current(), Some(2));
    }

    #[test]
    fn removing_last_current_track_stops_position() {
        let mut queue = PlayQueue::new(vec![0, 1]);
        queue.start(1);
        let outcome = queue.remove_at(1).unwrap();
        assert!(outcome.removed_current);
        assert_eq!(outcome.next_position, None);
        assert_eq!(queue.position(), None);
    }

    #[test]
    fn replacing_items_resets_position() {
        let mut queue = PlayQueue::new(vec![0, 1, 2]);
        queue.start(1);
        queue.replace_items(vec![5, 6]);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.current(), None);
        assert_eq!(queue.peek_next(), Some(5));
        assert!(queue.start(6));
        assert_eq!(queue.peek_next(), Some(5));
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut queue = PlayQueue::default();
        assert!(queue.is_empty());
        assert_eq!(queue.first(), None);
        assert_eq!(queue.peek_next(), None);
        assert_eq!(queue.peek_previous(), None);
        assert_eq!(queue.next_position(), None);
        assert_eq!(queue.previous_position(), None);
        assert!(!queue.start(0));
        assert_eq!(queue.remove_at(0), None);
        assert!(!queue.move_up(0));
        assert!(!queue.move_down(0));
    }
}
