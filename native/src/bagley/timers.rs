// Timers, alarms and reminders. They are kept in the settings (to_json), so they go off after a
// restart of the app as well; one that was missed while the PC slept comes back with how late it is.
use super::parse::weekday;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Timer,
    Alarm,
    Reminder,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u32,
    pub kind: Kind,
    pub label: String,
    /// When it goes off, in seconds since 1970: by the clock on the wall if `wall` (an alarm at
    /// seven is at seven after the clocks change too), else UTC.
    pub at: i64,
    pub wall: bool,
    /// how long a timer runs in all, in seconds
    pub len: i64,
    /// the weekdays it comes back on, bit 0 = Sunday; 0 = once
    pub every: u8,
}
impl Item {
    pub fn utc(&self, offset: i64) -> i64 {
        if self.wall {
            self.at - offset
        } else {
            self.at
        }
    }
    pub fn left(&self, now: i64, offset: i64) -> i64 {
        (self.utc(offset) - now).max(0)
    }
    /// Its time by the clock on the wall.
    pub fn local(&self, offset: i64) -> i64 {
        self.utc(offset) + offset
    }
}

/// Something that went off, and how many seconds ago it should have.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub item: Item,
    pub late: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timers {
    pub items: Vec<Item>,
    last: u32,
}

/// More than anybody can want; a broken settings file must not grow without end.
const MOST: usize = 64;

impl Timers {
    pub fn add(&mut self, kind: Kind, label: &str, at: i64, wall: bool, len: i64, every: u8) -> Option<u32> {
        if self.items.len() >= MOST {
            return None;
        }
        self.last = self.last.wrapping_add(1).max(1);
        let label = label.chars().take(200).collect();
        self.items.push(Item { id: self.last, kind, label, at, wall, len, every });
        Some(self.last)
    }
    pub fn get(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn cancel(&mut self, ids: &[u32]) -> usize {
        let n = self.items.len();
        self.items.retain(|i| !ids.contains(&i.id));
        n - self.items.len()
    }
    /// In the order they go off.
    pub fn sorted(&self, offset: i64) -> Vec<&Item> {
        let mut v: Vec<&Item> = self.items.iter().collect();
        v.sort_by_key(|i| i.utc(offset));
        v
    }
    /// When to look again (UTC), if there is anything to wait for.
    pub fn next(&self, offset: i64) -> Option<i64> {
        self.items.iter().map(|i| i.utc(offset)).min()
    }
    /// What has gone off by now. One that comes back is moved to its next day.
    pub fn due(&mut self, now: i64, offset: i64) -> Vec<Due> {
        let mut out: Vec<Due> = vec![];
        let local = now + offset;
        for i in &mut self.items {
            if i.utc(offset) > now {
                continue;
            }
            out.push(Due { item: i.clone(), late: now - i.utc(offset) });
            if i.every != 0 {
                let of_day = i.at.rem_euclid(86400);
                let today = local.div_euclid(86400);
                if let Some(d) = (0..8).map(|k| today + k).find(|d| i.every >> weekday(*d) & 1 != 0 && d * 86400 + of_day > local) {
                    i.at = d * 86400 + of_day;
                }
            }
        }
        self.items.retain(|i| i.utc(offset) > now);
        out.sort_by_key(|d| -d.late);
        out
    }
    /// The same thing again in a while ("snooze").
    pub fn again(&mut self, item: &Item, secs: i64, now: i64) -> Option<u32> {
        self.add(item.kind, &item.label, now + secs, false, secs, 0)
    }

    pub fn to_json(&self) -> Value {
        Value::Array(
            self.items
                .iter()
                .map(|i| {
                    let kind = match i.kind {
                        Kind::Timer => "timer",
                        Kind::Alarm => "alarm",
                        Kind::Reminder => "reminder",
                    };
                    json!({ "id": i.id, "kind": kind, "label": i.label, "at": i.at, "wall": i.wall, "len": i.len, "every": i.every })
                })
                .collect(),
        )
    }
    /// What cannot be read is left out.
    pub fn from_json(v: &Value) -> Timers {
        let mut t = Timers::default();
        for i in v.as_array().map(|a| a.as_slice()).unwrap_or(&[]).iter().take(MOST) {
            let kind = match i["kind"].as_str() {
                Some("timer") => Kind::Timer,
                Some("alarm") => Kind::Alarm,
                Some("reminder") => Kind::Reminder,
                _ => continue,
            };
            let Some(at) = i["at"].as_i64().filter(|a| (0..1 << 40).contains(a)) else { continue };
            let id = i["id"].as_u64().map(|n| n as u32).filter(|n| *n > 0 && t.get(*n).is_none()).unwrap_or(t.last + 1);
            t.last = t.last.max(id);
            t.items.push(Item {
                id,
                kind,
                label: i["label"].as_str().unwrap_or("").chars().take(200).collect(),
                at,
                wall: i["wall"].as_bool().unwrap_or(false),
                len: i["len"].as_i64().unwrap_or(0).clamp(0, 1 << 32),
                every: i["every"].as_u64().unwrap_or(0) as u8 & 0x7f,
            });
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_go_off_and_survive() {
        let (now, off) = (1_798_758_000, 3600);
        let mut t = Timers::default();
        let a = t.add(Kind::Timer, "čaj", now + 180, false, 180, 0).unwrap();
        t.add(Kind::Alarm, "", now + off + 7200, true, 0, 0b0111110).unwrap();
        t.add(Kind::Reminder, "nazovi mamu", now + 60, false, 0, 0).unwrap();
        let mut b = Timers::from_json(&serde_json::from_str(&t.to_json().to_string()).unwrap());
        assert_eq!(b, t);
        assert_eq!(b.next(off), Some(now + 60));
        assert!(b.due(now + 59, off).is_empty());
        let d = b.due(now + 200, off);
        assert_eq!(d.iter().map(|d| (d.item.label.as_str(), d.late)).collect::<Vec<_>>(), [("nazovi mamu", 140), ("čaj", 20)]);
        assert!(b.get(a).is_none() && b.items.len() == 1);
        // it comes back on the next of its days, at the same time of day
        let at = b.items[0].at;
        let d = b.due(now + 7200 + 5, off);
        assert_eq!((d.len(), d[0].late), (1, 5));
        assert!(b.items[0].at > at && (b.items[0].at - at) % 86400 == 0 && b.items[0].every >> weekday(b.items[0].at / 86400) & 1 == 1);
        // the PC was off for a month: once, not thirty times
        assert_eq!(b.due(now + 30 * 86400, off).len(), 1);
        assert_eq!(b.items.len(), 1);
        // the clocks change: still the same time on the wall
        assert_eq!(b.items[0].utc(7200), b.items[0].utc(3600) - 3600);
        assert_eq!(b.cancel(&[b.items[0].id]), 1);
        assert!(b.next(off).is_none());
    }

    #[test]
    fn a_broken_file_is_no_trouble() {
        for s in ["null", "3", "[1, null, {}]", r#"[{"kind":"timer"}]"#, r#"[{"kind":"timer","at":-5}]"#, r#"[{"kind":"what","at":5}]"#] {
            assert!(Timers::from_json(&serde_json::from_str(s).unwrap()).items.is_empty(), "{s}");
        }
        let t = Timers::from_json(&serde_json::from_str(r#"[{"kind":"timer","at":5,"id":3},{"kind":"alarm","at":9,"id":3,"every":255}]"#).unwrap());
        assert_eq!(t.items.iter().map(|i| (i.id, i.every)).collect::<Vec<_>>(), [(3, 0), (4, 127)]);
    }
}
