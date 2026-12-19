//! Owner variables travel as authored substitution text. The ordinary length
//! grammar checks the expression after each variable has a typed binding.
use super::{env, parse, Node, Refused};

pub(crate) fn substitutes(text: &str) -> Result<bool, Refused> {
    if parse::substitutes(text)? {
        return Ok(true);
    }
    Ok(expression(text, true).is_some())
}

pub(super) fn expression(text: &str, bind_keyboard: bool) -> Option<Node> {
    if !text.contains(env::KEYBOARD_BOTTOM)
        && !env::reads_bar_inset(text)
        && !env::reads_local_region(text)
        && !env::reads_window_insets(text)
        && !(text.contains(env::LOCAL_PREFIX) && text.contains(','))
    {
        return None;
    }
    if !parse::names_math(text) {
        return None;
    }
    parse::owner_tree(text, bind_keyboard)
}
