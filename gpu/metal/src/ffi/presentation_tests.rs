use super::*;
use crate::feedback::{Feedback, LIMIT};
fn answers(replies: &[Reply]) -> Vec<(u64, Presentation)> {
    replies
        .iter()
        .filter_map(|r| match &r.body {
            ReplyBody::Presentation(answer) => Some((r.submission.0, answer.clone())),
            _ => None,
        })
        .collect()
}
#[test]
fn late_handlers_keep_arrival_order_and_cannot_answer_twice() {
    let mut d = MetalDevice::new(Default::default()).unwrap();
    let mut callbacks = vec![];
    for n in 1..=2 {
        let ticket = d.feedback.ticket();
        callbacks.push(ticket.callback());
        d.feedback
            .commit(SubmissionId(n), 1, ticket, &mut d.replies);
    }
    callbacks[1](Some(2.5));
    callbacks[0](Some(0.0));
    callbacks[1](Some(3.0));
    assert_eq!(
        answers(&d.poll()),
        [
            (2, Presentation::Presented { at: 2_500_000_000 }),
            (1, Presentation::PresentSkipped),
        ]
    );
    assert!(d.poll().is_empty());
}
#[test]
fn six_hundred_answers_have_fixed_storage_and_refuse_lost_and_double() {
    let mut d = MetalDevice::new(Default::default()).unwrap();
    let mut records = vec![];
    for n in 1..=600 {
        let ticket = d.feedback.ticket();
        let callback = ticket.callback();
        d.feedback
            .commit(SubmissionId(n), 1, ticket, &mut d.replies);
        callback(Some(n as f64));
        records.extend(answers(&d.poll()));
        assert_eq!(d.feedback.capacity(), LIMIT + 1);
    }
    let correct = |records: &[(u64, Presentation)]| {
        let mut seen = [false; 600];
        for (id, answer) in records {
            if !(1..=600).contains(id)
                || std::mem::replace(&mut seen[*id as usize - 1], true)
                || *answer
                    != (Presentation::Presented {
                        at: id * 1_000_000_000,
                    })
            {
                return false;
            }
        }
        seen.into_iter().all(|shown| shown)
    };
    assert!(correct(&records));
    records.reverse();
    assert!(correct(&records));
    let last = records.pop().unwrap();
    assert!(!correct(&records));
    records.push(last.clone());
    records.push(last);
    assert!(!correct(&records));
}
#[test]
fn a_handler_before_commit_keeps_its_place_and_a_refused_encode_leaves_no_receipt() {
    let mut d = MetalDevice::new(Default::default()).unwrap();
    let older = d.feedback.ticket();
    let first = older.callback();
    d.feedback.commit(SubmissionId(1), 1, older, &mut d.replies);
    let abandoned = d.feedback.ticket();
    abandoned.callback()(Some(1.0));
    drop(abandoned);
    let newer = d.feedback.ticket();
    newer.callback()(None);
    first(Some(4.0));
    d.feedback.commit(SubmissionId(2), 1, newer, &mut d.replies);
    assert_eq!(
        answers(&d.poll()),
        [
            (2, Presentation::NotReported),
            (1, Presentation::Presented { at: 4_000_000_000 }),
        ]
    );
}
#[test]
fn loss_settles_the_old_generation_before_an_id_is_used_again() {
    let mut d = MetalDevice::new(Default::default()).unwrap();
    let pending = d.feedback.ticket();
    let stale = pending.callback();
    let id = SubmissionId(9);
    d.feedback.commit(id, 1, pending, &mut d.replies);
    d.lose_device();
    d.recover_device().unwrap();
    let next = d.feedback.ticket();
    let new = next.callback();
    d.feedback.commit(id, 2, next, &mut d.replies);
    stale(Some(2.0));
    new(Some(3.0));
    let replies = d.poll();
    let pictures: Vec<_> = replies
        .iter()
        .filter(|r| matches!(r.body, ReplyBody::Presentation(_)))
        .map(|r| r.generation)
        .collect();
    assert_eq!(pictures, [1, 2]);
    assert_eq!(
        answers(&replies),
        [
            (9, Presentation::PresentSkipped),
            (9, Presentation::Presented { at: 3_000_000_000 })
        ]
    );
}
#[test]
fn polling_settles_a_final_missing_handler_without_another_submission() {
    let mut d = MetalDevice::new(Default::default()).unwrap();
    let pending = d.feedback.ticket();
    let late = pending.callback();
    d.feedback
        .commit(SubmissionId(1), 1, pending, &mut d.replies);
    assert!(d.poll().is_empty());
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert_eq!(answers(&d.poll()), [(1, Presentation::PresentSkipped)]);
    late(Some(2.0));
    assert!(d.poll().is_empty());
}
#[test]
fn a_full_book_skips_the_oldest_and_ignores_its_late_handler() {
    let mut book = Feedback::default();
    let mut replies = vec![];
    let mut callbacks = vec![];
    for n in 1..=LIMIT + 1 {
        let ticket = book.ticket();
        callbacks.push(ticket.callback());
        book.commit(SubmissionId(n as u64), 1, ticket, &mut replies);
    }
    assert_eq!(answers(&replies), [(1, Presentation::PresentSkipped)]);
    assert_eq!(book.evicted(), 1);
    replies.clear();
    callbacks[0](Some(1.0));
    book.collect(&mut replies, false);
    assert!(replies.is_empty());
}

#[test]
fn a_display_reply_can_follow_five_more_submissions() {
    let mut book = Feedback::default();
    let mut replies = Vec::new();
    let first = book.ticket();
    let report = first.callback();
    book.commit(SubmissionId(1), 7, first, &mut replies);
    for n in 2..=6 {
        let ticket = book.ticket();
        book.commit(SubmissionId(n), 7, ticket, &mut replies);
    }
    report(Some(1.25));
    book.collect(&mut replies, false);
    assert_eq!(
        answers(&replies),
        [(1, Presentation::Presented { at: 1_250_000_000 })]
    );
    assert_eq!(replies[0].generation, 7);
    assert_eq!(book.evicted(), 0);
}
