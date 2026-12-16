use super::Effect;
use std::collections::HashMap;

type Offset = (u32, i16, i16);

/// Borrow consecutive displacements or look up effects by mounted node number.
pub enum Effects<'a> {
    Dense(u32, &'a [Offset]),
    Indexed(&'a HashMap<u32, Effect>),
}

fn movement((_, dx, dy): Offset) -> Effect {
    Effect {
        dx,
        dy,
        background: None,
    }
}

impl<'a> Effects<'a> {
    /// The caller supplies empty scratch storage for sparse or reordered rows.
    pub fn rows(offsets: &'a [Offset], map: &'a mut HashMap<u32, Effect>) -> Self {
        if let Some(&(first, _, _)) = offsets.first() {
            if offsets
                .windows(2)
                .all(|pair| pair[0].0.checked_add(1) == Some(pair[1].0))
            {
                return Self::Dense(first, offsets);
            }
        }
        for &offset in offsets {
            map.insert(offset.0, movement(offset));
        }
        Self::Indexed(map)
    }

    pub fn get(&self, id: u32) -> Effect {
        match self {
            Self::Dense(first, rows) => id
                .checked_sub(*first)
                .and_then(|i| rows.get(i as usize))
                .copied()
                .map(movement)
                .unwrap_or_default(),
            Self::Indexed(map) => map.get(&id).copied().unwrap_or_default(),
        }
    }
}
