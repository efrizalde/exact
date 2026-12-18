use super::*;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(crate) fn posted_keyboard(
        &mut self,
        _points: Option<f32>,
        _writes: &mut Vec<Write>,
    ) -> Verdict {
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        if self.inspect.dev.as_ref().is_some_and(|dev| dev.authored) {
            // The authored surface has no system keyboard to restore on clear.
            let height = _points.unwrap_or(0.);
            let mut sample = self.viewport_sample();
            sample.keyboard_height = height;
            // This is already a queued turn. Later input must stay behind it.
            match self.resize_placed_at::<false>(sample, 0., None, None, true) {
                Verdict::Accepted | Verdict::Idle => {}
                refused => return refused,
            }
            return match self.settle_keyboard(height, _writes) {
                Verdict::Idle => Verdict::Accepted,
                verdict => verdict,
            };
        }
        Verdict::AppRefused
    }

    /// LLP 1263.002 D2. Movement changes layout. Only a matching host completion
    /// may report the committed overlap, including the part cleared by placement.
    pub fn keyboard_settled(&mut self, height: f32) -> Verdict {
        self.settle_keyboard(height, &mut Vec::new())
    }

    fn settle_keyboard(&mut self, height: f32, writes: &mut Vec<Write>) -> Verdict {
        if !height.is_finite() || height < 0. {
            return Verdict::AppRefused;
        }
        let Some(env) = self.window.env.as_ref() else {
            return Verdict::Idle;
        };
        if env.env.keyboard_height != height || env.announced_keyboard == height {
            return Verdict::Idle;
        }
        let kind = exact_plan::EventKind::Keyboardgeometrychange;
        let Some(&root) = self.view.sites.roots.first() else {
            return Verdict::Idle;
        };
        if self
            .session
            .as_ref()
            .and_then(|s| s.handler(root, kind))
            .is_none()
        {
            return Verdict::Idle;
        }
        use exact_plan::Value;
        let payload = Value::record(vec![Value::Number(f64::from(height))]);
        let result = self.deliver_action(root, kind, Some(payload), writes);
        if result == Verdict::Accepted {
            if let Some(env) = self.window.env.as_mut() {
                env.announced_keyboard = height;
            }
        }
        result
    }
}
