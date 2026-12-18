use super::{
    atomic, css_whitespace, inline, parity, BoxStyle, Build, Child, ClearSide, Display, Document,
    FloatSide, LengthValue, Position, Resolved, WhiteSpace, Writing,
};

pub(super) fn plain_block(s: &Resolved) -> bool {
    s.unstyled && s.display == Display::Block && s.writing == Writing::default()
}

fn independent_flow(doc: &Document<'_>, styles: &[Resolved], body: usize) -> bool {
    plain_block(&styles[0])
        && plain_block(&styles[body])
        && doc.actions.is_empty()
        && styles
            .iter()
            .all(|s| !s.positioned && s.float == FloatSide::None)
}

fn group(doc: &Document<'_>, styles: &[Resolved], i: usize) -> bool {
    styles[i].display == Display::Block
        && styles[i].writing == Writing::default()
        && doc.elements[i]
            .parent
            .is_some_and(|p| doc.elements[p].name == "body")
}

fn fixed_inline(style: &BoxStyle) -> bool {
    matches!(
        style.display,
        Display::InlineGrid | Display::InlineFlex | Display::InlineBlock
    ) && matches!(style.size, [LengthValue::Px(_), LengthValue::Px(_)])
}

// Wrapping can change a block's height and move every later group. Only
// sizes inside independently sized atoms survive both changes.
pub(super) fn group_sizes_only(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
) -> bool {
    let Some(body) = doc.elements.iter().position(|el| el.name == "body") else {
        return false;
    };
    let in_group = |i: usize| {
        fixed_inline(&computed[i].style)
            && doc.elements[i]
                .parent
                .is_some_and(|p| group(doc, styles, p))
    };
    independent_flow(doc, styles, body)
        && crate::compare::only_local_geometry(
            doc,
            |i| in_group(i) || doc.elements[i].parent.is_some_and(in_group),
            |_| false,
        )
}

impl Build<'_, '_, '_> {
    // A label on its own line moves each inline block with its children.
    // The browser still lays out the labels when checking viewport overflow.
    pub(super) fn independent_label_lines(&self, body: usize) -> bool {
        let style = &self.styles[body];
        let elements = &self.doc.elements;
        let is_break = |child: &Child| {
            matches!(*child, Child::Element(i) if elements[i].name == "br"
                && elements[i].attrs.is_empty() && self.styles[i].unstyled)
        };
        // An intrinsically sized body could pass the label's width to a percentage minimum.
        self.styles[0].unstyled
            && style.only_margins
            && style.writing == Writing::default()
            && !self.checks_sticky_offset
            && self.local_geometry_only(body)
            && elements[body].children.split(is_break).all(|line| {
                let label = line
                    .iter()
                    .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)));
                line.iter().all(|child| match *child {
                    Child::Text(_) => true,
                    Child::Element(i) if self.styles[i].hidden => true,
                    Child::Element(i) => {
                        let s = &self.computed[i].style;
                        !label
                            && s.display == Display::InlineBlock
                            && s.position == Position::Relative
                            && s.size.iter().all(|v| matches!(v, LengthValue::Px(_)))
                    }
                })
            })
    }

    pub(super) fn local_geometry_only(&self, body: usize) -> bool {
        self.doc.actions.is_empty()
            && self
                .styles
                .iter()
                .all(|s| !s.positioned && s.float == FloatSide::None)
            && self.before_boxes.iter().all(Option::is_none)
            && crate::compare::only_local_geometry(
                self.doc,
                |id| id > body,
                |id| {
                    self.doc.elements[id].parent == Some(body)
                        && self.computed[id].style.position == Position::Relative
                },
            )
    }

    // A leading paragraph can move the floats together. With a fixed inline
    // size each grid still lays out its tracks in the same local space.
    pub(super) fn precedes_floats(&self, index: usize) -> bool {
        let elements = &self.doc.elements;
        let Some(body) = elements[index].parent else {
            return false;
        };
        let grid = |id: usize| {
            let style = &self.computed[id].style;
            elements[id].parent == Some(body)
                && self.styles[id].display == Display::Grid
                && style.float != FloatSide::None
                && style.position == Position::Relative
                && style.writing == Writing::default()
                && matches!(style.size[0], LengthValue::Px(_))
        };
        let floated = |i: usize| !self.styles[i].hidden && self.styles[i].float != FloatSide::None;
        let sizes_only = crate::compare::only_float_sizes(self.doc, body, floated);
        (sizes_only || elements[index].name == "p")
            && !self.styles[index].font.monospace()
            && elements[body].name == "body"
            && [0, body, index]
                .into_iter()
                .all(|i| plain_block(&self.styles[i]))
            && elements[index]
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(_)))
            && self.before_boxes.iter().all(Option::is_none)
            && self.styles.iter().all(|s| !s.positioned)
            && self.doc.actions.is_empty()
            && !self.checks_sticky_offset
            && elements[body].children.iter().all(|child| match *child {
                Child::Text(ref text) => css_whitespace(text),
                Child::Element(i) if i == index || self.styles[i].hidden => true,
                Child::Element(i) if i < index => {
                    plain_block(&self.styles[i]) && elements[i].children.is_empty()
                }
                Child::Element(i) if sizes_only => {
                    floated(i)
                        || (elements[i].name == "br" && self.styles[i].clear == ClearSide::Both)
                }
                Child::Element(i) => grid(i),
            })
            && (sizes_only
                || crate::compare::only_local_geometry(
                    self.doc,
                    |i| grid(i) || elements[i].parent.is_some_and(grid),
                    grid,
                ))
    }

    pub(super) fn atomic_gaps(&self, index: usize, children: &[Child]) -> bool {
        if self.checks_sticky_offset || self.styles[index].font.ready(self.doc) {
            return false;
        }
        if self.doc.elements[index].name != "body" {
            return self.group_sizes_only
                && group(self.doc, self.styles, index)
                && self.computed[index].text.white_space == WhiteSpace::Normal
                && children.iter().all(|child| match child {
                    Child::Text(t) => css_whitespace(t),
                    Child::Element(id) => {
                        fixed_inline(&self.computed[*id].style) && !self.subtree_has_text(*id)
                    }
                });
        }
        if children
            .iter()
            .any(|child| matches!(child, Child::Text(t) if !css_whitespace(t)))
        {
            return independent_flow(self.doc, self.styles, index)
                && self.before_boxes.iter().all(Option::is_none)
                && children.iter().all(|child| match child {
                    Child::Text(_) => true,
                    Child::Element(id) => {
                        self.computed[*id].style.position == Position::Relative
                            && matches!(self.styles[*id].display, Display::Flex | Display::Grid)
                    }
                })
                && crate::compare::only_local_geometry(
                    self.doc,
                    |id| id > index,
                    |parent| parent > index,
                );
        }
        let only_inline_containers = children.iter().all(|child| match child {
            Child::Text(t) => css_whitespace(t),
            Child::Element(id) => {
                let s = &self.styles[*id];
                s.hidden
                    || s.positioned
                    || s.float != FloatSide::None
                    || self.doc.elements[*id].name == "br"
                    || (inline(s.display)
                        && s.display != Display::Inline
                        && (!self.subtree_has_text(*id)
                            || (s.font.ready(self.doc) && atomic(s.display))))
            }
        });
        (only_inline_containers || self.independent_inline_spacing(index, children))
            && crate::compare::only_local_geometry(
                self.doc,
                |id| id > index,
                |id| {
                    self.doc.elements[id].parent == Some(index)
                        && self.computed[id].style.position == Position::Relative
                },
            )
    }

    // Replaced inlines and inline containers take their available width from
    // the containing block. A space may move them to another line, so the
    // checker must observe only geometry local to each box.
    fn independent_inline_spacing(&self, body: usize, children: &[Child]) -> bool {
        independent_flow(self.doc, self.styles, body)
            && self.before_boxes.iter().all(Option::is_none)
            && children.iter().all(|child| match child {
                Child::Text(t) => css_whitespace(t),
                Child::Element(id) => match self.styles[*id].display {
                    Display::InlineGrid | Display::InlineFlex | Display::InlineBlock => true,
                    Display::Inline => self.leaves[*id].is_some(),
                    Display::Block => {
                        plain_block(&self.styles[*id]) && self.doc.elements[*id].children.is_empty()
                    }
                    _ => false,
                },
            })
    }

    pub(super) fn plain_text_block(&self, id: usize) -> bool {
        plain_block(&self.styles[id])
            && !self.styles[id].font.monospace()
            && self.doc.elements[id]
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(_)))
    }

    // A scroll container establishes its own formatting context. Text in
    // sibling blocks can move it, but cannot size it or position its children.
    pub(super) fn local_scroll_checks(&self, body: usize) -> bool {
        let scroll = |id: usize| self.computed[id].style.is_scroll_container();
        let direct = |id: usize| self.doc.elements[id].parent == Some(body);
        !self.checks_sticky_offset
            && independent_flow(self.doc, self.styles, body)
            && self.before_boxes.iter().all(Option::is_none)
            && self.doc.elements[body]
                .children
                .iter()
                .all(|child| match child {
                    Child::Text(t) => css_whitespace(t),
                    Child::Element(id) => {
                        let s = &self.styles[*id];
                        s.hidden
                            || self.plain_text_block(*id)
                            || match s.display {
                                Display::Flex | Display::Grid => true,
                                Display::Block | Display::InlineBlock => scroll(*id),
                                _ => false,
                            }
                    }
                })
            && crate::compare::only_local_geometry(
                self.doc,
                |id| {
                    (direct(id) && scroll(id))
                        || self.doc.elements[id].parent.is_some_and(|p| {
                            direct(p)
                                && (scroll(p) || (atomic(self.styles[p].display) && scroll(id)))
                        })
                },
                |p| direct(p) && scroll(p) && self.computed[p].style.position == Position::Relative,
            )
    }
}
