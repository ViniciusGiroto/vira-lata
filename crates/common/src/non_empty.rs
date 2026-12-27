//! A list with at least one item, such as the profiles: one is always active.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

/// In files, a plain list.
#[derive(Clone, Debug, PartialEq)]
pub struct NonEmpty<T> {
    first: T,
    rest: Vec<T>,
}

impl<T> NonEmpty<T> {
    pub fn new(first: T) -> Self {
        let rest = Vec::new();
        Self { first, rest }
    }

    pub fn count(&self) -> usize {
        self.rest.len() + 1
    }

    pub fn last_index(&self) -> usize {
        self.rest.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.first).chain(&self.rest)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        std::iter::once(&mut self.first).chain(&mut self.rest)
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.iter().nth(index)
    }

    /// The first item stands in for one that does not exist.
    pub fn get_or_first(&self, index: usize) -> &T {
        self.get(index).unwrap_or(&self.first)
    }

    pub fn get_or_first_mut(&mut self, index: usize) -> &mut T {
        let rest = index.checked_sub(1).and_then(|i| self.rest.get_mut(i));
        rest.unwrap_or(&mut self.first)
    }

    pub fn push(&mut self, item: T) {
        self.rest.push(item);
    }

    /// The last remaining item stays.
    pub fn remove(&mut self, index: usize) {
        if index > 0 {
            let mut at = 1..;
            self.rest.retain(|_| at.next() != Some(index));
            return;
        }
        let mut rest = std::mem::take(&mut self.rest).into_iter();
        if let Some(next) = rest.next() {
            self.first = next;
        }
        self.rest = rest.collect();
    }
}

impl<T: Serialize> Serialize for NonEmpty<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for NonEmpty<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut items = Vec::deserialize(deserializer)?.into_iter();
        let first = items
            .next()
            .ok_or_else(|| D::Error::custom("the list is empty"))?;
        let rest = items.collect();
        Ok(Self { first, rest })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> NonEmpty<u8> {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn always_has_an_item() {
        let mut items = NonEmpty::new(1);
        items.remove(0);
        assert_eq!(items, list("[1]"));
        items.push(2);
        items.push(3);
        assert_eq!((items.count(), items.last_index()), (3, 2));
        assert_eq!([0, 1, 2, 9].map(|i| *items.get_or_first(i)), [1, 2, 3, 1]);
        *items.get_or_first_mut(2) = 4;
        items.remove(9);
        items.remove(1);
        assert_eq!(items, list("[1, 4]"));
        items.remove(0);
        assert_eq!(items, list("[4]"));
    }

    #[test]
    fn is_a_plain_list_in_files() {
        assert_eq!(serde_json::to_string(&list("[1,2,3]")).unwrap(), "[1,2,3]");
        assert!(serde_json::from_str::<NonEmpty<u8>>("[]").is_err());
    }
}
