use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

use crate::model::{AlarmConfig, AlarmRepeat};

/// Weekday bitmask helpers (bit 0 = Monday .. bit 6 = Sunday).
pub const WEEKDAY_NAMES: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];

pub fn weekday_bit(idx: u32) -> u8 {
    1u8 << (idx % 7)
}

pub fn has_weekday(mask: u8, idx: u32) -> bool {
    (mask & weekday_bit(idx)) != 0
}

fn local_datetime_to_ts(naive: NaiveDateTime) -> Option<i64> {
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp())
}

/// Computes the next fire timestamp (Unix seconds) strictly after `now` for the given repeat rule.
pub fn compute_next_fire_ts(repeat: &AlarmRepeat, now: DateTime<Local>) -> Option<i64> {
    let now_ts = now.timestamp();
    match *repeat {
        AlarmRepeat::Once {
            year,
            month,
            day,
            hour,
            minute,
        } => {
            let date = NaiveDate::from_ymd_opt(year, month, day)?;
            let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
            let ts = local_datetime_to_ts(date.and_time(time))?;
            if ts > now_ts {
                Some(ts)
            } else {
                None
            }
        }
        AlarmRepeat::Daily { hour, minute } => {
            let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
            let today = now.date_naive();
            if let Some(ts) = local_datetime_to_ts(today.and_time(time)) {
                if ts > now_ts {
                    return Some(ts);
                }
            }
            let tomorrow = today + Duration::days(1);
            local_datetime_to_ts(tomorrow.and_time(time))
        }
        AlarmRepeat::Weekly {
            days_mask,
            hour,
            minute,
        } => {
            if days_mask == 0 {
                return None;
            }
            let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
            let today = now.date_naive();
            for offset in 0..=7 {
                let candidate_date = today + Duration::days(offset);
                let wd = candidate_date.weekday().num_days_from_monday();
                if has_weekday(days_mask, wd) {
                    if let Some(ts) = local_datetime_to_ts(candidate_date.and_time(time)) {
                        if ts > now_ts {
                            return Some(ts);
                        }
                    }
                }
            }
            None
        }
    }
}

/// Checks if an alarm should fire at `now`. If so, updates `next_fire_ts` / `snooze_ts`
/// cleanly so it won't double-fire, and returns `true`.
pub fn poll_and_advance_alarm(alarm: &mut AlarmConfig, now: DateTime<Local>) -> bool {
    if !alarm.enabled {
        return false;
    }
    let now_ts = now.timestamp();

    // Snooze takes precedence if set
    if let Some(snooze_ts) = alarm.snooze_ts {
        if now_ts >= snooze_ts {
            alarm.snooze_ts = None;
            return true;
        }
    }

    if let Some(fire_ts) = alarm.next_fire_ts {
        if now_ts >= fire_ts {
            match alarm.repeat {
                AlarmRepeat::Once { .. } => {
                    alarm.enabled = false;
                    alarm.next_fire_ts = None;
                }
                AlarmRepeat::Daily { .. } | AlarmRepeat::Weekly { .. } => {
                    alarm.next_fire_ts = compute_next_fire_ts(&alarm.repeat, now);
                }
            }
            return true;
        }
    } else {
        // Recover missing next_fire_ts for recurring alarms
        if !matches!(alarm.repeat, AlarmRepeat::Once { .. }) {
            alarm.next_fire_ts = compute_next_fire_ts(&alarm.repeat, now);
        }
    }

    false
}

/// Sets a temporary snooze reminder `minutes` from now without altering recurring schedules.
pub fn snooze_alarm(alarm: &mut AlarmConfig, minutes: i64, now: DateTime<Local>) {
    alarm.enabled = true;
    alarm.snooze_ts = Some((now + Duration::minutes(minutes)).timestamp());
}

/// Human-readable Chinese summary of an alarm configuration.
pub fn format_alarm_summary(alarm: &AlarmConfig) -> String {
    if !alarm.enabled {
        return "未启用".to_string();
    }
    let base = match alarm.repeat {
        AlarmRepeat::Once {
            year,
            month,
            day,
            hour,
            minute,
        } => format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"),
        AlarmRepeat::Daily { hour, minute } => format!("每天 {hour:02}:{minute:02}"),
        AlarmRepeat::Weekly {
            days_mask,
            hour,
            minute,
        } => {
            if days_mask == 0x7F {
                format!("每天 {hour:02}:{minute:02}")
            } else if days_mask == 0x1F {
                format!("工作日 {hour:02}:{minute:02}")
            } else if days_mask == 0x60 {
                format!("周末 {hour:02}:{minute:02}")
            } else {
                let mut days = Vec::new();
                for i in 0..7 {
                    if has_weekday(days_mask, i) {
                        days.push(WEEKDAY_NAMES[i as usize]);
                    }
                }
                format!("每周{} {hour:02}:{minute:02}", days.join("、"))
            }
        }
    };
    if let Some(snooze_ts) = alarm.snooze_ts {
        if let Some(dt) = Local.timestamp_opt(snooze_ts, 0).single() {
            return format!("{base} (稍后 {})", dt.format("%H:%M"));
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_and_weekly_schedule() {
        // 2026-12-28 is Monday
        let base_naive = NaiveDate::from_ymd_opt(2026, 12, 28)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let now = Local.from_local_datetime(&base_naive).single().unwrap();

        // Daily at 10:30 -> same day
        let ts_same = compute_next_fire_ts(&AlarmRepeat::Daily { hour: 10, minute: 30 }, now).unwrap();
        let dt_same = Local.timestamp_opt(ts_same, 0).single().unwrap();
        assert_eq!(dt_same.day(), 28);
        assert_eq!(dt_same.hour_min(), (10, 30));

        // Daily at 09:00 -> next day
        let ts_next = compute_next_fire_ts(&AlarmRepeat::Daily { hour: 9, minute: 0 }, now).unwrap();
        let dt_next = Local.timestamp_opt(ts_next, 0).single().unwrap();
        assert_eq!(dt_next.day(), 29);

        // Weekly on Wednesday (bit 2) at 08:15 -> Dec 30
        let ts_wed = compute_next_fire_ts(
            &AlarmRepeat::Weekly {
                days_mask: weekday_bit(2),
                hour: 8,
                minute: 15,
            },
            now,
        )
        .unwrap();
        let dt_wed = Local.timestamp_opt(ts_wed, 0).single().unwrap();
        assert_eq!(dt_wed.day(), 30);

        // Once alarm fires and disables itself
        let mut cfg = AlarmConfig {
            enabled: true,
            repeat: AlarmRepeat::Once {
                year: 2026,
                month: 12,
                day: 28,
                hour: 10,
                minute: 0,
            },
            message: "test".to_string(),
            sound: true,
            next_fire_ts: Some(now.timestamp() - 1),
            snooze_ts: None,
        };
        assert!(poll_and_advance_alarm(&mut cfg, now));
        assert!(!cfg.enabled);
        assert!(!poll_and_advance_alarm(&mut cfg, now));
    }

    trait HourMin {
        fn hour_min(&self) -> (u32, u32);
    }
    impl HourMin for DateTime<Local> {
        fn hour_min(&self) -> (u32, u32) {
            use chrono::Timelike;
            (self.hour(), self.minute())
        }
    }
}
