//! What an order becomes, given what it received and what time it is. One pure function,
//! [`decide`], so the rules can be read, and tested, as a table. [`payment`] gathers the
//! facts and carries out what it decides.
//!
//! - A transfer is **timely** when its block's time is at or before the **deadline** (the
//!   window's end and the inclusion grace). When its webhook arrived never matters.
//! - The **hold end** is how long after the deadline an order stays `seen`, its stock
//!   reserved, waiting for a timely payment to confirm.
//!
//! | Received | When | Order becomes |
//! |---|---|---|
//! | timely confirmed >= amount | any time | `delivered`, or `late_payment` with nothing left |
//! | confirmed >= amount (only with late transfers) | any time | `manual_review` |
//! | otherwise | up to the deadline | `awaiting_payment`, `partial` or `seen`, by the timely total |
//! | timely total >= amount | before the hold end | `seen` |
//! | timely total >= amount | from the hold end on | `manual_review` |
//! | some confirmed money (own or stray) | after the deadline | `manual_review` |
//! | nothing confirmed | after the deadline | `expired` |
//!
//! `delivered`, `late_payment` and `failed` are final.
//!
//! [`payment`]: super::payment
use num_bigint::BigUint;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Creating,
    AwaitingPayment,
    Partial,
    Seen,
    Delivered,
    Expired,
    LatePayment,
    ManualReview,
    Failed,
}
impl Status {
    const ALL: [(Status, &'static str); 9] = [
        (Status::Creating, "creating"),
        (Status::AwaitingPayment, "awaiting_payment"),
        (Status::Partial, "partial"),
        (Status::Seen, "seen"),
        (Status::Delivered, "delivered"),
        (Status::Expired, "expired"),
        (Status::LatePayment, "late_payment"),
        (Status::ManualReview, "manual_review"),
        (Status::Failed, "failed"),
    ];
    pub fn parse(name: &str) -> anyhow::Result<Self> {
        Self::ALL
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(status, _)| *status)
            .ok_or_else(|| anyhow::anyhow!("unknown order status {name}"))
    }
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(status, _)| *status == self)
            .map_or("", |(_, name)| name)
    }
    /// Nothing that arrives changes it any more.
    pub fn is_final(self) -> bool {
        matches!(self, Self::Delivered | Self::LatePayment | Self::Failed)
    }
}

/// The moments of an order, in Unix seconds.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// The last moment a block may have to count as timely.
    pub deadline: i64,
    /// From when a timely payment still unconfirmed no longer holds stock.
    pub hold_end: i64,
}
impl Times {
    pub fn new(expires_at: i64, grace_minutes: i64, hold_hours: i64) -> Self {
        let deadline = expires_at + grace_minutes * 60;
        Self {
            deadline,
            hold_end: deadline + hold_hours * 3600,
        }
    }
    /// When an order of this status must be looked at again without a new transfer: just
    /// after its deadline, then at its hold end. None: never.
    pub fn due(&self, status: Status, now: i64) -> Option<i64> {
        matches!(
            status,
            Status::Creating | Status::AwaitingPayment | Status::Partial | Status::Seen
        )
        .then(|| {
            if now <= self.deadline {
                self.deadline + 1
            } else {
                self.hold_end
            }
        })
    }
}

/// What an order's state is decided from. Amounts count transfers of the order's own
/// token and network, in its smallest unit.
#[derive(Clone, Debug)]
pub struct Facts {
    pub status: Status,
    pub expected: BigUint,
    /// Timely and confirmed.
    pub timely_confirmed: BigUint,
    /// Timely, confirmed or only seen.
    pub timely: BigUint,
    /// Confirmed, timely or late.
    pub confirmed: BigUint,
    /// A transfer in another token or on another network has confirmed.
    pub stray_confirmed: bool,
    pub now: i64,
    pub times: Times,
    /// The order's stock (and codes, and access) can be had: it is reserved for it, or
    /// enough is left.
    pub stock: bool,
}

/// The status the order has now.
pub fn decide(f: &Facts) -> Status {
    if f.status.is_final() {
        return f.status;
    }
    if f.timely_confirmed >= f.expected {
        return if f.stock {
            Status::Delivered
        } else {
            Status::LatePayment
        };
    }
    if f.confirmed >= f.expected {
        return Status::ManualReview;
    }
    if f.now <= f.times.deadline {
        return match f.status {
            Status::AwaitingPayment | Status::Partial | Status::Seen => {
                if f.timely >= f.expected {
                    Status::Seen
                } else if f.timely > BigUint::default() {
                    Status::Partial
                } else {
                    Status::AwaitingPayment
                }
            }
            other => other,
        };
    }
    if f.timely >= f.expected {
        if f.now >= f.times.hold_end {
            return Status::ManualReview;
        }
        // An order whose stock was released takes it again, or stays as it is.
        return match f.status {
            Status::Expired | Status::ManualReview if !f.stock => f.status,
            _ => Status::Seen,
        };
    }
    if f.stray_confirmed || f.confirmed > BigUint::default() {
        Status::ManualReview
    } else {
        Status::Expired
    }
}

#[cfg(test)]
mod tests {
    use super::Status::*;
    use super::*;

    const DEADLINE: i64 = 1000;
    const HOLD_END: i64 = 2000;
    /// Before the deadline, at it, between it and the hold end, at the hold end.
    const EARLY: i64 = 500;
    const HELD: i64 = 1500;

    /// A row: status, (timely confirmed, timely, confirmed) of 10, stray confirmed, now,
    /// stock, and what comes of it.
    type Row = (Status, (u32, u32, u32), bool, i64, bool, Status);

    #[test]
    fn the_rules() {
        let table: &[Row] = &[
            // 1. Paid in time: delivered from any non-final status, however late.
            (AwaitingPayment, (10, 10, 10), false, EARLY, true, Delivered),
            (Partial, (10, 10, 10), false, EARLY, true, Delivered),
            (Seen, (12, 12, 12), false, HELD, true, Delivered),
            (Expired, (10, 10, 10), false, 1_000_000, true, Delivered),
            (ManualReview, (10, 10, 10), true, 1_000_000, true, Delivered),
            (Expired, (10, 10, 10), false, HELD, false, LatePayment),
            (Seen, (10, 10, 10), false, EARLY, false, LatePayment),
            // Final statuses stay, whatever arrives.
            (Delivered, (0, 0, 0), true, 1_000_000, false, Delivered),
            (LatePayment, (10, 10, 10), false, HELD, true, LatePayment),
            (Failed, (0, 0, 0), false, 1_000_000, true, Failed),
            // 2. Paid only with late transfers: the merchant's, never delivered.
            (Expired, (0, 0, 10), false, HELD, true, ManualReview),
            (Seen, (4, 4, 10), false, HELD, true, ManualReview),
            (
                ManualReview,
                (4, 4, 10),
                false,
                1_000_000,
                true,
                ManualReview,
            ),
            (
                AwaitingPayment,
                (0, 0, 10),
                false,
                EARLY,
                true,
                ManualReview,
            ),
            // 3. Up to the deadline, by the timely total, also back down.
            (
                AwaitingPayment,
                (0, 0, 0),
                false,
                EARLY,
                true,
                AwaitingPayment,
            ),
            (AwaitingPayment, (0, 4, 0), false, EARLY, true, Partial),
            (Partial, (4, 4, 4), true, DEADLINE, true, Partial),
            (Partial, (4, 10, 4), false, EARLY, true, Seen),
            (Seen, (0, 4, 0), false, EARLY, true, Partial),
            (Seen, (0, 0, 0), false, EARLY, true, AwaitingPayment),
            (
                AwaitingPayment,
                (0, 0, 0),
                true,
                EARLY,
                true,
                AwaitingPayment,
            ),
            (Creating, (0, 0, 0), false, DEADLINE, true, Creating),
            (Expired, (0, 4, 0), false, EARLY, true, Expired),
            // 4. After it: seen and held until the hold end.
            (Seen, (0, 10, 0), false, DEADLINE + 1, true, Seen),
            (Partial, (4, 10, 4), false, HELD, true, Seen),
            (AwaitingPayment, (0, 10, 0), false, HELD, true, Seen),
            (Expired, (0, 10, 0), false, HELD, true, Seen),
            (Expired, (0, 10, 0), false, HELD, false, Expired),
            (ManualReview, (4, 10, 4), false, HELD, true, Seen),
            (ManualReview, (4, 10, 4), false, HELD, false, ManualReview),
            (Seen, (0, 10, 0), false, HOLD_END - 1, true, Seen),
            (Seen, (0, 10, 0), false, HOLD_END, true, ManualReview),
            (Expired, (0, 10, 0), false, HOLD_END, true, ManualReview),
            (
                ManualReview,
                (0, 10, 0),
                false,
                HOLD_END,
                true,
                ManualReview,
            ),
            // Not enough: expired, or the merchant's when money confirmed.
            (
                AwaitingPayment,
                (0, 0, 0),
                false,
                DEADLINE + 1,
                true,
                Expired,
            ),
            (Creating, (0, 0, 0), false, DEADLINE + 1, true, Expired),
            (Partial, (0, 4, 0), false, HELD, true, Expired),
            (Seen, (0, 0, 0), false, HELD, true, Expired),
            (ManualReview, (0, 0, 0), false, 1_000_000, true, Expired),
            (Partial, (4, 4, 4), false, HELD, true, ManualReview),
            (Seen, (4, 4, 4), false, HELD, true, ManualReview),
            (AwaitingPayment, (0, 0, 4), false, HELD, true, ManualReview),
            (AwaitingPayment, (0, 0, 0), true, HELD, true, ManualReview),
            (Expired, (0, 0, 0), true, 1_000_000, false, ManualReview),
            (Expired, (0, 0, 0), false, 1_000_000, false, Expired),
        ];
        for row in table {
            let &(status, (timely_confirmed, timely, confirmed), stray, now, stock, expected) = row;
            let facts = Facts {
                status,
                expected: 10u32.into(),
                timely_confirmed: timely_confirmed.into(),
                timely: timely.into(),
                confirmed: confirmed.into(),
                stray_confirmed: stray,
                now,
                times: Times {
                    deadline: DEADLINE,
                    hold_end: HOLD_END,
                },
                stock,
            };
            assert_eq!(decide(&facts), expected, "{row:?}");
        }
    }

    #[test]
    fn an_order_is_looked_at_after_its_deadline_then_at_its_hold_end() {
        let times = Times::new(100, 5, 24);
        assert_eq!((times.deadline, times.hold_end), (400, 400 + 86_400));
        for open in [Creating, AwaitingPayment, Partial, Seen] {
            assert_eq!(times.due(open, 400), Some(401));
        }
        assert_eq!(times.due(Seen, 401), Some(times.hold_end));
        for closed in [Delivered, Expired, LatePayment, ManualReview, Failed] {
            assert_eq!(times.due(closed, 0), None);
        }
    }

    #[test]
    fn statuses_have_the_names_the_database_keeps() {
        for (status, name) in Status::ALL {
            assert_eq!(
                (Status::parse(name).unwrap(), status.name()),
                (status, name)
            );
        }
        assert!(Status::parse("paid").is_err());
    }
}
