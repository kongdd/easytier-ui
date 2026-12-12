use super::{Peer, PunchFailure, Targets};
use easytier_ui::inspect::{Rates, bytes};
use std::cmp::Ordering;

pub(super) struct Row<'a> {
    pub peer: &'a Peer,
    pub targets: Option<Targets>,
    pub failure: Option<&'a PunchFailure>,
    pub rates: Rates,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Column {
    Ip,
    Name,
    Remote,
    Route,
    Protocol,
    Log,
    Latency,
    Sent,
    Received,
    Loss,
    Nat,
    Version,
    Upload,
    Download,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sort {
    pub active: Option<Column>,
    pub descending: bool,
}

impl Sort {
    pub fn toggle(&mut self, column: Column) {
        match (self.active == Some(column), self.descending) {
            (false, _) => *self = Self { active: Some(column), descending: false },
            (true, false) => self.descending = true,
            (true, true) => *self = Self::default(),
        }
    }

    pub fn apply(&self, rows: &mut [Row<'_>]) {
        use Column::*;
        let Some(column) = self.active else { return };
        let first_remote = usize::from(rows.first().is_some_and(|row| row.peer.is_local()));
        rows[first_remote..].sort_by(|a, b| {
            let (x, y) = (a.peer, b.peer);
            match column {
                Ip => self.compare(x.ipv4(), y.ipv4()),
                Name => self.compare(text(&x.hostname), text(&y.hostname)),
                Remote => self.compare(Some(a.targets.is_some()), Some(b.targets.is_some())),
                Route => self.compare(x.route_hops(), y.route_hops()),
                Protocol => self.compare(text(&x.protocol), text(&y.protocol)),
                Log => self.compare(Some(severity(a)), Some(severity(b))),
                Latency => self.compare(number(&x.latency), number(&y.latency)),
                Sent => self.compare(bytes(&x.upload), bytes(&y.upload)),
                Received => self.compare(bytes(&x.download), bytes(&y.download)),
                Loss => self.compare(number(&x.loss), number(&y.loss)),
                Nat => self.compare(text(&x.nat), text(&y.nat)),
                Version => self.compare(text(&x.version), text(&y.version)),
                Upload => self.compare(a.rates.0, b.rates.0),
                Download => self.compare(a.rates.1, b.rates.1),
            }
        });
    }

    // Unknown values stay last in both directions.
    fn compare<T: PartialOrd>(&self, a: Option<T>, b: Option<T>) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) => {
                let order = a.partial_cmp(&b).unwrap_or(Ordering::Equal);
                if self.descending { order.reverse() } else { order }
            }
            (a, b) => b.is_some().cmp(&a.is_some()),
        }
    }
}

fn text(value: &str) -> Option<&str> {
    (!matches!(value.trim(), "" | "-" | "—")).then_some(value)
}

fn number(value: &str) -> Option<f64> {
    value
        .trim()
        .trim_end_matches('%')
        .trim()
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

fn severity(row: &Row<'_>) -> u8 {
    if row.failure.is_some_and(|f| f.count() > 0) { 2 } else { u8::from(row.peer.is_relay()) }
}
