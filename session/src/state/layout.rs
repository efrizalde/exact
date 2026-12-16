use super::*;

impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    pub(super) fn layout(&mut self, measures: &[(String, String)]) -> Result<Vec<f64>, String> {
        let mut nodes = Vec::with_capacity(measures.len());
        for (target, _) in measures {
            let found = self.engine.sync(Question::Find {
                test_id: target.clone(),
            });
            self.absorb(None);
            match found {
                Ok(Answered::Node(Some(node))) => nodes.push(node),
                Ok(Answered::Node(None)) => return Err(format!("no node has test ID {target:?}")),
                _ => return Err(format!("could not resolve test ID {target:?}")),
            }
        }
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
