use super::Staged;

impl Staged {
    /// Seed: leave out the last changed side row, from the revision and the projection.
    pub(crate) fn drop_last_row(&mut self) {
        struct Last<'a>(&'a mut exact_scene::Sides, bool);
        impl exact_scene::Visit for Last<'_> {
            fn side<R: exact_scene::Side>(&mut self) {
                if !self.1 {
                    self.1 = R::of_mut(self.0).pop_last().is_some();
                }
            }
        }
        exact_scene::each_side(&mut Last(&mut self.rows, false));
    }
}
