//! GTK projection of an accepted screen or widget arena.
use super::drawing;
use exact_sdui_host::{ChartVectorLowering, ProjectedAction, ProjectedScene};
use gtk4::{accessible::Property, prelude::*, Box as Column, Button, Label, Orientation, Scale};
use std::{collections::HashMap, rc::Rc};

pub enum Island {
    Button(String),
    Editor(gtk4::Entry),
}

pub enum Input {
    Press(u16, u32),
    Island(String, String, u32),
    Slide(u16, f64),
}

pub fn column(spacing: i32) -> Column {
    Column::new(Orientation::Vertical, spacing)
}

pub fn label(value: &str, style: &str) -> Label {
    let label = Label::builder().label(value).xalign(0.).wrap(true).build();
    if !style.is_empty() {
        label.add_css_class(style)
    }
    label
}

pub fn button(value: &str) -> Button {
    let button = Button::with_label(value);
    if let Some(label) = button.child().and_downcast::<Label>() {
        label.set_wrap(true);
        label.set_xalign(0.);
    }
    button
}

pub struct Region {
    pub root: Column,
    texts: HashMap<u16, Label>,
    buttons: Vec<(u16, Button)>,
    pub chart: Option<drawing::Chart>,
}

impl Region {
    pub fn new() -> Self {
        Self {
            root: column(12),
            texts: HashMap::new(),
            buttons: Vec::new(),
            chart: None,
        }
    }

    pub fn mount(
        &mut self,
        scene: &ProjectedScene,
        island: impl Fn(&str, &str) -> String,
        on_input: impl Fn(Input) + 'static,
    ) {
        self.mount_controls(
            scene,
            |name, key| Island::Button(island(name, key)),
            on_input,
        );
    }

    pub fn mount_controls(
        &mut self,
        scene: &ProjectedScene,
        mut island: impl FnMut(&str, &str) -> Island,
        on_input: impl Fn(Input) + 'static,
    ) {
        let focused = self
            .buttons
            .iter()
            .find(|(_, button)| button.has_focus())
            .map(|(i, _)| *i);
        self.buttons.clear();
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        self.texts.clear();
        self.chart = None;
        if scene.nodes.is_empty() {
            self.root
                .append(&label("This content is unavailable", "lead"));
            return;
        }
        let emit = Rc::new(on_input);
        let mut parents = HashMap::new();
        let rev = scene.revision;
        let mut caption = None;
        for node in &scene.nodes {
            let parent = node
                .parent_idx
                .and_then(|idx| parents.get(&idx))
                .unwrap_or(&self.root);
            let index = node.node_idx;
            let value = node.value.as_deref().unwrap_or(&node.text);
            match node.semantic_tag {
                "column" | "row" | "card" | "component-island" => {
                    let children = column(10);
                    if matches!(node.semantic_tag, "card" | "component-island") {
                        children.add_css_class("sheet");
                    }
                    if let Some((component, slot)) = &node.island {
                        match island(component, slot) {
                            Island::Editor(field) => children.append(&field),
                            Island::Button(title) => {
                                let control = button(&title);
                                let emit = emit.clone();
                                let component = component.clone();
                                let slot = slot.clone();
                                control.connect_clicked(move |_| {
                                    emit(Input::Island(component.clone(), slot.clone(), rev))
                                });
                                children.append(&control);
                                self.buttons.push((index, control));
                            }
                        }
                    }
                    parent.append(&children);
                    parents.insert(index, children);
                }
                "button" if !matches!(node.action, ProjectedAction::None) => {
                    let control = button(node.label.as_deref().unwrap_or(value));
                    let emit = emit.clone();
                    control.connect_clicked(move |_| emit(Input::Press(index, rev)));
                    parent.append(&control);
                    self.buttons.push((index, control));
                }
                "slider" => {
                    if let (Some(cell), Some(lo), Some(hi), Some(step), Some(initial)) = (
                        node.bound_cell,
                        node.min,
                        node.max,
                        node.step,
                        node.number_value,
                    ) {
                        let scale = Scale::with_range(Orientation::Horizontal, lo, hi, step);
                        scale.set_value(initial);
                        scale.set_draw_value(false);
                        scale.set_round_digits(2);
                        scale.set_hexpand(true);
                        let name = node.aria_label.as_deref().or(caption).unwrap_or("Value");
                        scale.update_property(&[Property::Label(name)]);
                        let emit = emit.clone();
                        scale.connect_value_changed(move |scale| {
                            let step_value = lo + ((scale.value() - lo) / step).round() * step;
                            let next = step_value.clamp(lo, hi);
                            if (scale.value() - next).abs() > 1e-8 {
                                scale.set_value(next);
                            } else {
                                emit(Input::Slide(cell, next));
                            }
                        });
                        parent.append(&scale);
                    }
                }
                "chart" => {
                    let chart = drawing::Chart::new();
                    parent.append(&chart.root);
                    self.chart = Some(chart);
                }
                _ => {
                    let text = if value.is_empty() {
                        node.label.as_deref().unwrap_or_default()
                    } else {
                        value
                    };
                    if text.is_empty() {
                        continue;
                    }
                    let style = if node.semantic_tag == "kpi" {
                        "number"
                    } else if self.texts.is_empty()
                        && !scene.nodes.iter().any(|n| n.bound_cell.is_some())
                    {
                        "lead"
                    } else {
                        ""
                    };
                    let line = label(text, style);
                    parent.append(&line);
                    self.texts.insert(index, line);
                    caption = Some(text.split(':').next().unwrap_or(text));
                }
            }
        }
        if let Some(index) = focused {
            if let Some((_, button)) = self
                .buttons
                .iter()
                .find(|(i, _)| *i == index)
                .or_else(|| self.buttons.first())
            {
                button.grab_focus();
            }
        }
    }

    /// Preserve focus and the pointer grab while a slider changes its dependents.
    pub fn update(
        &self,
        scene: &ProjectedScene,
        chart: Option<ChartVectorLowering>,
    ) -> Result<(), String> {
        for node in &scene.nodes {
            if let Some(text) = self.texts.get(&node.node_idx) {
                text.set_text(node.value.as_deref().unwrap_or(&node.text));
            }
        }
        if let (Some(area), Some(data)) = (&self.chart, chart) {
            area.replace(data)?;
        }
        Ok(())
    }
}
