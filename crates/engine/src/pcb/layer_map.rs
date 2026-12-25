use super::layer::PcbLayerId;

#[derive(Clone, PartialEq, Default)]
pub struct LayerMap<V>(Vec<(PcbLayerId, V)>);

pub struct Entry<'a, V> {
    map: &'a mut LayerMap<V>,
    key: PcbLayerId,
}

impl<'a, V: Default> Entry<'a, V> {
    pub fn or_default(self) -> &'a mut V {
        let at = match self.map.find(&self.key) {
            Ok(at) => at,
            Err(at) => {
                self.map.0.reserve_exact(1);
                self.map.0.insert(at, (self.key, V::default()));
                at
            }
        };
        &mut self.map.0[at].1
    }
}

type Pairs<'a, V> = std::iter::Map<std::slice::Iter<'a, (PcbLayerId, V)>, fn(&'a (PcbLayerId, V)) -> (&'a PcbLayerId, &'a V)>;
type PairsMut<'a, V> = std::iter::Map<std::slice::IterMut<'a, (PcbLayerId, V)>, fn(&'a mut (PcbLayerId, V)) -> (&'a PcbLayerId, &'a mut V)>;

impl<V> LayerMap<V> {
    fn find(&self, key: &PcbLayerId) -> Result<usize, usize> {
        self.0.binary_search_by_key(key, |pair| pair.0)
    }

    pub fn get(&self, key: &PcbLayerId) -> Option<&V> {
        self.find(key).ok().map(|at| &self.0[at].1)
    }

    pub fn get_mut(&mut self, key: &PcbLayerId) -> Option<&mut V> {
        self.find(key).ok().map(|at| &mut self.0[at].1)
    }

    pub fn contains_key(&self, key: &PcbLayerId) -> bool {
        self.find(key).is_ok()
    }

    pub fn insert(&mut self, key: PcbLayerId, value: V) -> Option<V> {
        match self.find(&key) {
            Ok(at) => Some(std::mem::replace(&mut self.0[at].1, value)),
            Err(at) => {
                self.0.reserve_exact(1);
                self.0.insert(at, (key, value));
                None
            }
        }
    }

    pub fn remove(&mut self, key: &PcbLayerId) -> Option<V> {
        self.find(key).ok().map(|at| self.0.remove(at).1)
    }

    pub fn entry(&mut self, key: PcbLayerId) -> Entry<'_, V> {
        Entry { map: self, key }
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn iter(&self) -> Pairs<'_, V> {
        self.0.iter().map(|pair| (&pair.0, &pair.1))
    }

    pub fn iter_mut(&mut self) -> PairsMut<'_, V> {
        self.0.iter_mut().map(|pair| (&pair.0, &mut pair.1))
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &PcbLayerId> {
        self.0.iter().map(|pair| &pair.0)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> {
        self.0.iter().map(|pair| &pair.1)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> {
        self.0.iter_mut().map(|pair| &mut pair.1)
    }
}

impl<V> std::ops::Index<&PcbLayerId> for LayerMap<V> {
    type Output = V;

    fn index(&self, key: &PcbLayerId) -> &V {
        self.get(key).expect("the layer map holds the layer")
    }
}

impl<V: std::fmt::Debug> std::fmt::Debug for LayerMap<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V> FromIterator<(PcbLayerId, V)> for LayerMap<V> {
    fn from_iter<I: IntoIterator<Item = (PcbLayerId, V)>>(pairs: I) -> LayerMap<V> {
        let mut map = LayerMap(Vec::new());
        for (key, value) in pairs {
            map.insert(key, value);
        }
        map
    }
}

impl<V> IntoIterator for LayerMap<V> {
    type Item = (PcbLayerId, V);
    type IntoIter = std::vec::IntoIter<(PcbLayerId, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, V> IntoIterator for &'a LayerMap<V> {
    type Item = (&'a PcbLayerId, &'a V);
    type IntoIter = Pairs<'a, V>;

    fn into_iter(self) -> Pairs<'a, V> {
        self.iter()
    }
}

impl<'a, V> IntoIterator for &'a mut LayerMap<V> {
    type Item = (&'a PcbLayerId, &'a mut V);
    type IntoIter = PairsMut<'a, V>;

    fn into_iter(self) -> PairsMut<'a, V> {
        self.iter_mut()
    }
}
