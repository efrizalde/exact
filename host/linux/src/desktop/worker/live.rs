use super::*;

// A region starts quietly. Speak only additions and changed labels in reading order.
#[derive(Default)]
pub(super) struct LiveRegions(HashMap<Target, HashMap<Target, String>>);

impl LiveRegions {
    pub(super) fn changes(&mut self, controls: &[Control]) -> Vec<(Target, bool, String)> {
        let before = std::mem::take(&mut self.0);
        let mut owners = HashMap::new();
        let mut messages = Vec::new();
        for c in controls {
            let owner = match (c.hidden, c.meta.live.as_deref()) {
                (true, _) | (_, Some("off")) => None,
                (_, Some(level @ ("polite" | "assertive"))) => {
                    self.0.insert(c.target, HashMap::new());
                    messages.push((c.target, level == "assertive", String::new()));
                    Some(messages.len() - 1)
                }
                _ => c.parent.and_then(|id| owners.get(&id).copied()),
            };
            let Some(index) = owner else { continue };
            if c.group {
                owners.insert(c.target, index);
            }
            if !matches!(c.kind, Kind::Text | Kind::Button | Kind::Pressable) || c.title.is_empty()
            {
                continue;
            }
            let (id, _, message) = &mut messages[index];
            if before
                .get(id)
                .is_some_and(|old| old.get(&c.target) != Some(&c.title))
            {
                if !message.is_empty() {
                    message.push(' ');
                }
                message.push_str(&c.title);
            }
            self.0
                .get_mut(id)
                .unwrap()
                .insert(c.target, c.title.clone());
        }
        messages.retain(|(_, _, message)| !message.is_empty());
        messages
    }
}
