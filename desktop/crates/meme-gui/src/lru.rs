//! 有上限的快取：超過上限時丟最久沒用到的。縮圖紋理用它，10,000 張不能全放在 GPU 上。

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

pub struct Lru<K, V> {
    capacity: usize,
    clock: u64,
    entries: HashMap<K, (u64, V)>,
    by_age: BTreeMap<u64, K>,
}

impl<K: Hash + Eq + Clone, V> Lru<K, V> {
    pub fn new(capacity: usize) -> Lru<K, V> {
        Lru {
            capacity: capacity.max(1),
            clock: 0,
            entries: HashMap::new(),
            by_age: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// 拿值，並把它算成「剛用過」。
    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.clock += 1;
        let now = self.clock;
        let (age, _) = self.entries.get_mut(key)?;
        self.by_age.remove(age);
        *age = now;
        self.by_age.insert(now, key.clone());
        self.entries.get(key).map(|(_, v)| v)
    }

    /// 放進去（同一個鍵就換掉舊值），回傳因為超過上限被丟掉的。
    pub fn insert(&mut self, key: K, value: V) -> Vec<(K, V)> {
        self.clock += 1;
        if let Some((age, _)) = self.entries.remove(&key) {
            self.by_age.remove(&age);
        }
        self.by_age.insert(self.clock, key.clone());
        self.entries.insert(key, (self.clock, value));
        let mut evicted = Vec::new();
        while self.entries.len() > self.capacity {
            let Some((_, oldest)) = self.by_age.pop_first() else {
                break;
            };
            if let Some((_, v)) = self.entries.remove(&oldest) {
                evicted.push((oldest, v));
            }
        }
        evicted
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (age, v) = self.entries.remove(key)?;
        self.by_age.remove(&age);
        Some(v)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.by_age.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_capacity_drops_the_least_recently_used() {
        let mut lru = Lru::new(3);
        for k in 1..=3 {
            assert!(lru.insert(k, k * 10).is_empty());
        }
        assert_eq!(lru.get(&1), Some(&10), "用過 1，最舊的變成 2");
        assert_eq!(lru.insert(4, 40), vec![(2, 20)]);
        assert!(!lru.contains(&2));
        assert_eq!(lru.len(), 3);
        assert_eq!(lru.insert(5, 50), vec![(3, 30)]);
        assert!(lru.contains(&1) && lru.contains(&4) && lru.contains(&5));
    }

    #[test]
    fn reinserting_a_key_replaces_it_without_growing() {
        let mut lru = Lru::new(2);
        lru.insert("a", 1);
        lru.insert("b", 2);
        assert!(lru.insert("a", 3).is_empty());
        assert_eq!(lru.len(), 2);
        assert_eq!(lru.insert("c", 4), vec![("b", 2)], "重放 a 等於用過 a");
        assert_eq!(lru.remove(&"a"), Some(3));
        assert_eq!(lru.len(), 1);
    }

    #[test]
    fn four_hundred_cap_holds_under_a_long_scroll() {
        let mut lru = Lru::new(400);
        let mut dropped = 0;
        for k in 0..10_000 {
            dropped += lru.insert(k, ()).len();
            assert!(lru.len() <= 400);
        }
        assert_eq!(dropped, 10_000 - 400);
        assert!(lru.contains(&9_999) && !lru.contains(&9_599));
    }
}
