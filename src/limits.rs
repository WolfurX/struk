//! What keeps an open paste form from spending without bound: a few checks per caller in a short
//! window, and a ceiling on checks per UTC day.

use std::collections::HashMap;

use crate::ledger::{Ledger, filed_since};

fn env_number(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// The ceiling shared by the form, the bot and the agent, counted from the ledger itself so it
/// holds across processes: `STRUK_DAILY_CAP` receipts per UTC day (300 when unset).
pub fn day_has_room(ledger: &Ledger, now: i64) -> Result<(), String> {
    let cap = env_number("STRUK_DAILY_CAP", 300);
    if filed_since(&ledger.summaries(), now - now.rem_euclid(86_400), None) >= cap {
        return Err(format!("today's limit of {cap} checks is used up; it resets at 00:00 UTC"));
    }
    Ok(())
}

/// Room for one more check sent in by a visitor (form or bot): visitors share what the daily cap
/// leaves after the agent's own share, so they can never use up the agent's.
pub fn visitor_room(ledger: &Ledger, now: i64) -> Result<(), String> {
    day_has_room(ledger, now)?;
    let share = env_number("STRUK_DAILY_CAP", 300).saturating_sub(env_number("STRUK_AGENT_DAILY", 200));
    let midnight = now - now.rem_euclid(86_400);
    let used = ledger.summaries().iter().filter(|s| s.checked_ts >= midnight && s.source != "telegram").count();
    if used >= share {
        return Err(format!("today's {share} checks for visitors are used up; they reset at 00:00 UTC"));
    }
    Ok(())
}

/// How many more posts the agent may read now on its own: at most `STRUK_AGENT_HOURLY` (10 when
/// unset) in the current UTC hour, so the feed stays live all day, and `STRUK_AGENT_DAILY` (200)
/// in the day. Links visitors send in are filed as `telegram_link` and do not use this budget.
pub fn agent_room(ledger: &Ledger, now: i64) -> usize {
    let all = ledger.summaries();
    let (midnight, hour) = (now - now.rem_euclid(86_400), now - now.rem_euclid(3_600));
    let day = env_number("STRUK_AGENT_DAILY", 200).saturating_sub(filed_since(&all, midnight, Some("telegram")));
    let this_hour = env_number("STRUK_AGENT_HOURLY", 10).saturating_sub(filed_since(&all, hour, Some("telegram")));
    if day_has_room(ledger, now).is_ok() { day.min(this_hour) } else { 0 }
}

pub const WINDOW_S: i64 = 600;
pub const PER_CALLER: usize = 5;

pub struct Limits {
    daily_cap: u32,
    day: i64,
    used_today: u32,
    recent: HashMap<String, Vec<i64>>,
}

impl Limits {
    pub fn new(daily_cap: u32) -> Self {
        Limits { daily_cap, day: 0, used_today: 0, recent: HashMap::new() }
    }

    /// The cap from `STRUK_DAILY_CAP`, 300 when unset.
    pub fn from_env() -> Self {
        Self::new(std::env::var("STRUK_DAILY_CAP").ok().and_then(|v| v.parse().ok()).unwrap_or(300))
    }

    /// Counts one check for `caller` at `now`, or says why it may not run.
    pub fn take(&mut self, caller: &str, now: i64) -> Result<(), String> {
        let day = now.div_euclid(86_400);
        if day != self.day {
            (self.day, self.used_today) = (day, 0);
            self.recent.clear();
        }
        if self.used_today >= self.daily_cap {
            return Err(format!("today's limit of {} checks is used up; it resets at 00:00 UTC", self.daily_cap));
        }
        let times = self.recent.entry(caller.to_string()).or_default();
        times.retain(|t| now - t < WINDOW_S);
        if times.len() >= PER_CALLER {
            let wait_min = (WINDOW_S - (now - times[0])) / 60 + 1;
            return Err(format!("{PER_CALLER} checks in 10 minutes is the limit for one caller; try again in {wait_min} min"));
        }
        times.push(now);
        self.used_today += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caller_gets_five_in_ten_minutes_and_the_day_has_a_ceiling() {
        let mut limits = Limits::new(7);
        let t = 1_796_300_000; // 2026-12-03, 12:13 UTC
        for i in 0..5 {
            assert!(limits.take("a", t + i).is_ok());
        }
        assert!(limits.take("a", t + 5).unwrap_err().contains("try again in 10 min"));
        // Another caller is not held back; the first is free again once its window has passed.
        assert!(limits.take("b", t + 6).is_ok());
        assert!(limits.take("a", t + 600).is_ok());
        // Seven used: the day is full for everyone until midnight UTC.
        assert!(limits.take("c", t + 601).unwrap_err().contains("resets at 00:00 UTC"));
        assert!(limits.take("c", t + 86_400).is_ok());
    }
}
