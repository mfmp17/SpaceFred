use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// How long a key press the keyboard tap saw may wait for Carbon to deliver it.
const DELIVERY_DEADLINE: Duration = Duration::from_millis(750);
/// How far a Carbon delivery may come before the tap reports the same press.
const DELIVERY_LEAD: Duration = Duration::from_millis(250);
/// Maximum in-flight presses or early deliveries kept at once.
const MAX_WATCHED: usize = 8;

/// Pairs key presses the keyboard tap saw with the hotkeys Carbon delivered, so
/// a press macOS never delivered is noticed instead of silently doing nothing.
///
/// The tap and Carbon report the same press separately, in either order, both
/// on the main thread. A delivery matches at most one press.
#[derive(Debug, Default)]
pub(crate) struct DeliveryWatch {
    pending: VecDeque<(u32, Instant)>,
    delivered: VecDeque<(u32, Instant)>,
}

impl DeliveryWatch {
    pub(crate) fn pressed(&mut self, id: u32, now: Instant) {
        self.delivered
            .retain(|&(_, at)| now.saturating_duration_since(at) <= DELIVERY_LEAD);
        if let Some(index) = self
            .delivered
            .iter()
            .position(|&(delivered, _)| delivered == id)
        {
            self.delivered.remove(index);
            return;
        }
        push_bounded(&mut self.pending, (id, now));
    }

    pub(crate) fn delivered(&mut self, id: u32, now: Instant) {
        if let Some(index) = self.pending.iter().position(|&(pending, _)| pending == id) {
            self.pending.remove(index);
        } else {
            self.delivered
                .retain(|&(_, at)| now.saturating_duration_since(at) <= DELIVERY_LEAD);
            push_bounded(&mut self.delivered, (id, now));
        }
    }

    /// The oldest hotkey whose press went undelivered past the deadline, if any.
    pub(crate) fn missed(&mut self, now: Instant) -> Option<u32> {
        let index = self
            .pending
            .iter()
            .position(|&(_, at)| now.saturating_duration_since(at) >= DELIVERY_DEADLINE)?;
        self.pending.remove(index).map(|(id, _)| id)
    }

    pub(crate) fn clear(&mut self) {
        self.pending.clear();
        self.delivered.clear();
    }
}

fn push_bounded(queue: &mut VecDeque<(u32, Instant)>, item: (u32, Instant)) {
    if queue.len() >= MAX_WATCHED {
        queue.pop_front();
    }
    queue.push_back(item);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn a_delivery_after_the_press_is_not_a_miss() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.pressed(3, start);
        watch.delivered(3, ms(start, 5));
        assert_eq!(watch.missed(ms(start, 2_000)), None);
    }

    #[test]
    fn a_delivery_before_the_press_is_not_a_miss() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.delivered(3, start);
        watch.pressed(3, ms(start, 5));
        assert_eq!(watch.missed(ms(start, 2_000)), None);
    }

    #[test]
    fn an_undelivered_press_is_reported_once_after_the_deadline() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.pressed(3, start);
        assert_eq!(watch.missed(ms(start, 100)), None);
        assert_eq!(watch.missed(ms(start, 800)), Some(3));
        assert_eq!(watch.missed(ms(start, 900)), None);
    }

    #[test]
    fn an_old_delivery_does_not_cover_a_later_press() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.delivered(3, start);
        watch.pressed(3, ms(start, 1_000));
        assert_eq!(watch.missed(ms(start, 2_000)), Some(3));
    }

    #[test]
    fn one_delivery_covers_only_one_press() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.delivered(3, start);
        watch.pressed(3, ms(start, 5));
        watch.pressed(3, ms(start, 10));
        assert_eq!(watch.missed(ms(start, 1_000)), Some(3));
    }

    #[test]
    fn a_different_hotkey_does_not_cover_the_press() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.pressed(3, start);
        watch.delivered(4, ms(start, 5));
        assert_eq!(watch.missed(ms(start, 1_000)), Some(3));
    }

    #[test]
    fn a_second_press_within_the_deadline_does_not_drop_watching_the_first() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.pressed(3, start);
        watch.pressed(4, ms(start, 100));
        watch.delivered(4, ms(start, 105));
        assert_eq!(watch.missed(ms(start, 749)), None);
        assert_eq!(watch.missed(ms(start, 750)), Some(3));
        assert_eq!(watch.missed(ms(start, 1_000)), None);
    }

    #[test]
    fn multiple_missed_presses_report_in_fifo_order_and_respect_the_cap() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        for id in 1..=10 {
            watch.pressed(id, ms(start, u64::from(id) * 10));
        }
        let mut missed = Vec::new();
        while let Some(id) = watch.missed(ms(start, 2_000)) {
            missed.push(id);
        }
        assert_eq!(missed, vec![3, 4, 5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn rapid_early_deliveries_each_match_their_own_press() {
        let start = Instant::now();
        let mut watch = DeliveryWatch::default();
        watch.delivered(3, start);
        watch.delivered(4, ms(start, 5));
        watch.pressed(4, ms(start, 10));
        watch.pressed(3, ms(start, 15));
        assert_eq!(watch.missed(ms(start, 2_000)), None);
    }
}
