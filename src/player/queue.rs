//! 播放队列：保存曲库索引的顺序并维护当前播放位置。
//!
//! Batch 3 的队列默认是当前歌曲列表的完整顺序；后续 Batch 4 的队列页与随机/循环模式
//! 直接操作这层，不用改动引擎和 UI。

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayQueue {
    /// 队列中的曲目索引（对应 MusicApp.tracks 的下标）。
    order: Vec<usize>,
    /// 当前曲目在 `order` 中的位置。
    position: Option<usize>,
}

#[allow(dead_code)]
impl PlayQueue {
    pub fn new(order: Vec<usize>) -> Self {
        Self {
            order,
            position: None,
        }
    }

    pub fn replace_items(&mut self, order: Vec<usize>) {
        self.order = order;
        self.position = None;
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// 当前队列的只读顺序（曲库下标），供队列页面展示与持久化。
    pub fn items(&self) -> &[usize] {
        &self.order
    }

    pub fn position(&self) -> Option<usize> {
        self.position
    }

    /// 标记当前播放位置（恢复队列后使用）；越界返回 false。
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

    /// 在当前队列中定位并开始某一首；不在队列中则返回 false。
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
    pub fn first(&self) -> Option<usize> {
        self.order.first().copied()
    }

    /// 下一首的曲目索引（末尾循环回开头），不修改当前位置。
    pub fn peek_next(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let next_position = match self.position {
            Some(position) => (position + 1) % self.order.len(),
            None => 0,
        };
        self.order.get(next_position).copied()
    }

    /// 上一首的曲目索引（开头循环到末尾），不修改当前位置。
    pub fn peek_previous(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let previous_position = match self.position {
            Some(position) => (position + self.order.len() - 1) % self.order.len(),
            None => 0,
        };
        self.order.get(previous_position).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_navigates_and_wraps() {
        let mut queue = PlayQueue::new(vec![10, 20, 30]);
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
    fn items_and_position_accessors() {
        let mut queue = PlayQueue::new(vec![2, 0, 1]);
        assert_eq!(queue.items(), &[2, 0, 1]);
        assert_eq!(queue.position(), None);
        assert!(queue.set_position(2));
        assert_eq!(queue.position(), Some(2));
        assert_eq!(queue.current(), Some(1));
        assert!(!queue.set_position(3));
        assert_eq!(queue.position(), Some(2));
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut queue = PlayQueue::default();
        assert!(queue.is_empty());
        assert_eq!(queue.first(), None);
        assert_eq!(queue.peek_next(), None);
        assert_eq!(queue.peek_previous(), None);
        assert!(!queue.start(0));
    }
}
