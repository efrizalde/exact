use super::*;

impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    pub(super) fn configure_test(&mut self, op: Op) -> Answer {
        if self.test_work.is_none() {
            return Answer::Verdict(Verdict::AppRefused);
        }
        match op {
            Op::TestViewport(mut size, edges) => {
                size.font = self.engine.read_engine().viewport_sample().font;
                self.resize(Op::TestViewport(size, edges))
            }
            Op::TestPreference {
                ref name,
                ref value,
            } => {
                let verdict = self.engine.test_preference(name, value);
                self.absorb(None);
                if verdict == Verdict::Accepted {
                    self.journal_call(op);
                }
                Answer::Verdict(verdict)
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn resize(&mut self, op: Op) -> Answer {
        let (verdict, arrival) = between::resize(&mut self.engine, &op, None);
        self.absorb(None);
        if verdict == Verdict::Accepted {
            let record = Between::Resize(op, arrival);
            self.between.push((self.journal.len(), record));
        }
        Answer::Verdict(verdict)
    }

    pub(super) fn layout(&mut self, measures: &[(String, String)]) -> Result<Vec<f64>, String> {
        let nodes = measures
            .iter()
            .map(|(target, _)| self.test_node(target))
            .collect::<Result<Vec<_>, _>>()?;
        let tables = self
            .engine
            .resolved()?
            .ok_or("open the app before reading layout")?;
        let mut producer = exact_scene::Producer::new(1, 1)?;
        producer.walked(tables)?;
        let scene = producer.snapshot();
        let scrolled = self.engine.scroll_offsets();
        nodes
            .into_iter()
            .zip(measures)
            .map(|(node, (target, dimension))| {
                let (x, y, w, h) = scene
                    .window_frame(node)
                    .ok_or_else(|| format!("{target:?} has no layout box"))?;
                if scene.navigation_covered(node) {
                    return Err(format!("{target:?} is covered by another route"));
                }
                let [mut x, mut y, w, h] = [x, y, w, h].map(f64::from);
                // A scroller's content travels with its offset; its own box stays in place.
                let mut at = node;
                while let Some(parent) = scene.parent(at) {
                    if let Some((_, [across, down])) = scrolled.iter().find(|s| s.0 == parent) {
                        (x, y) = (x - across, y - down);
                    }
                    at = parent;
                }
                Ok(match dimension.as_str() {
                    "width" => w,
                    "height" => h,
                    "x" | "left" => x,
                    "y" | "top" => y,
                    "right" => x + w,
                    "bottom" => y + h,
                    "centerX" => x + w / 2.,
                    "centerY" => y + h / 2.,
                    "baseline" => {
                        y + f64::from(
                            scene.text_baseline(node).ok_or_else(|| {
                                format!("{target:?} has no reported text baseline")
                            })?,
                        )
                    }
                    _ => return Err(format!("unknown layout measurement {dimension:?}")),
                })
            })
            .collect()
    }
}
