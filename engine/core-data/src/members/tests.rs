use super::*;

#[test]
fn one_member_delivery_touches_only_its_record() {
    for size in [8, 10_000] {
        for fail in [false, true] {
            for eager in [false, true] {
                let mut live = Live::default();
                live.stale = size;
                let mut order = Vec::with_capacity(size);
                let mut positions = Vec::with_capacity(size);
                for id in 0..size {
                    order.push(id);
                    positions.push(Positions::One(id));
                    live.by_id.push(Some(Rc::new(Member {
                        asked: Asked::default(),
                        value: Value::Number(0.),
                        failure: None,
                    })));
                }
                live.order = Rc::new(order);
                live.positions = Rc::new(positions);
                let mut reply = Land::new(&live);
                let value = if fail {
                    Err(Failure::unspecified())
                } else {
                    Ok(Value::Number(42.))
                };
                reply.add(&live, size / 2, value, 0);
                if eager {
                    let _ = reply.aggregate(&live);
                }
                live.install_reply(reply);
                let touched = live.visited.borrow().len();
                assert_eq!(
                    (touched, live.writes.get()),
                    (if eager { size } else { 1 }, 1)
                );
                assert_eq!(live.failed(), fail);
                println!(
                    "{size} members, failure={fail}, eager={eager}, {touched} records touched, {} updated",
                    live.writes.get()
                );
            }
        }
    }
}
