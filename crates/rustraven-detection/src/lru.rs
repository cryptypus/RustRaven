use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// A map that forgets what was used longest ago once it is full. What it forgets depends
/// only on the order of calls, never on hashing or the clock.
#[derive(Debug)]
pub(crate) struct Lru<V> {
    entries: HashMap<Arc<str>, (u64, V)>,
    order: BTreeMap<u64, Arc<str>>,
    uses: u64,
    capacity: usize,
}

/// At most this many stale entries are removed per call to [`Lru::expire`]. One entry is
/// added per event at most, so two are enough to keep up, and one event with a wrong time
/// far in the future cannot empty the map.
const EXPIRED_PER_CALL: usize = 2;

impl<V> Lru<V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            uses: 0,
            capacity: capacity.max(1),
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Does not count as use.
    pub fn get(&self, key: &str) -> Option<&V> {
        self.entries.get(key).map(|(_, value)| value)
    }

    /// The value for the key, created if missing.
    pub fn touch(&mut self, key: &str, create: impl FnOnce() -> V) -> &mut V {
        self.uses += 1;
        let key: Arc<str> = match self.entries.get(key) {
            Some((used, _)) => self.order.remove(used).unwrap_or_else(|| key.into()),
            None => {
                if self.entries.len() >= self.capacity {
                    self.remove_oldest();
                }
                key.into()
            }
        };
        self.order.insert(self.uses, Arc::clone(&key));
        let slot = self.entries.entry(key).or_insert_with(|| (0, create()));
        slot.0 = self.uses;
        &mut slot.1
    }

    pub fn expire(&mut self, stale: impl Fn(&V) -> bool) {
        for _ in 0..EXPIRED_PER_CALL {
            let oldest = self.order.first_key_value();
            if !oldest.is_some_and(|(_, key)| self.get(key).is_some_and(&stale)) {
                return;
            }
            self.remove_oldest();
        }
    }

    fn remove_oldest(&mut self) {
        if let Some((_, key)) = self.order.pop_first() {
            self.entries.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_used_is_forgotten() {
        let mut map = Lru::new(2);
        *map.touch("a", || 0) = 1;
        map.touch("b", || 2);
        assert_eq!(*map.touch("a", || 9), 1);
        map.touch("c", || 3);
        assert_eq!(
            (map.get("a"), map.get("b"), map.get("c")),
            (Some(&1), None, Some(&3))
        );
        assert_eq!((map.len(), map.order.len()), (2, 2));
    }

    #[test]
    fn expiry_is_gradual() {
        let mut map = Lru::new(10);
        for key in ["a", "b", "c"] {
            map.touch(key, || 0);
        }
        map.expire(|_| true);
        assert_eq!(map.len(), 1);
        map.expire(|_| false);
        assert_eq!(map.len(), 1);
    }
}
