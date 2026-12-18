use super::*;
use exact_plan::Operand;

/// `op` with each operand byte zero, or a `Call` of `call`, then `Return`.
fn body(op: Opcode, call: u8) -> Vec<u8> {
    let mut body = vec![op as u8];
    for operand in op.operands() {
        body.resize(
            body.len()
                + match operand {
                    Operand::U8 | Operand::Enum(_) => 1,
                    Operand::U16 => 2,
                    Operand::U32 | Operand::Idx(_) | Operand::Str => 4,
                    Operand::F64 => 8,
                },
            0,
        );
    }
    if op == Opcode::Call {
        body[1] = call;
    }
    body.push(Opcode::Return as u8);
    body
}

/// Each instruction that chooses what the next reads, runs another body, or reads or
/// writes anything but the item and its index is refused, by name.
#[test]
fn a_body_that_branches_or_reads_beyond_its_item_is_not_its_items_own() {
    let refused: Vec<String> = (Opcode::ALL.iter())
        .filter(|op| **op != Opcode::Call && !own(&body(**op, 0)))
        .map(|op| format!("{op:?}"))
        .collect();
    assert_eq!(refused, REFUSED);
    assert!(!own(&[Opcode::LoadItem as u8]), "a body cut short");
    // The item and the index of an enclosing occurrence.
    for op in [Opcode::LoadItem, Opcode::LoadIndex] {
        let mut outer = body(op, 0);
        outer[1] = 1;
        assert!(!own(&outer), "{op:?} of an enclosing occurrence");
    }
}
const REFUSED: [&str; 29] = [
    "LoadSlot",
    "LoadDerive",
    "LoadResource",
    "LoadParam",
    "LoadBound",
    "Jump",
    "JumpIfFalse",
    "JumpIfNone",
    "StoreSlot",
    "Command",
    "Send",
    "Refresh",
    "PendingResource",
    "PendingMutation",
    "FailedResource",
    "NativeProps",
    "Map",
    "Filter",
    "FailureResource",
    "FailedMutation",
    "FailureMutation",
    "CurrentResource",
    "MoreResource",
    "RetryResource",
    "HasMoreResource",
    "CappedResource",
    "PendingMoreResource",
    "FailedMoreResource",
    "FailureMoreResource",
];

/// Each library entry that answers from the router, the clock, the plan's words or the
/// mounted tree, or that runs another body, is refused, by name.
#[test]
fn a_call_that_answers_from_more_than_its_arguments_is_not_its_items_own() {
    let refused: Vec<&str> = (Stdlib::ALL.iter().enumerate())
        .filter(|(wire, _)| !own(&body(Opcode::Call, *wire as u8)))
        .map(|(_, call)| call.name())
        .collect();
    assert_eq!(refused, CALLS);
}
const CALLS: [&str; 24] = [
    "performanceNow",
    "open",
    "push",
    "replace",
    "back",
    "select",
    "go",
    "reset",
    "stack",
    "top",
    "depth",
    "params",
    "searchParam",
    "t",
    "map",
    "filter",
    "frame",
    "measure",
    "elementFromPoint",
    "elementsFromPoint",
    "querySelectorAll",
    "rangeFrame",
    "sharedFiles",
    "fragment",
];
