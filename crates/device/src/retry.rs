//! Расписание повторов (`watch`, daemon): 1, 2, 4, 8, 16 с и дальше раз в 30 с.
//! Своего таймера нет: вызывающий ждёт событие не дольше, чем до `next`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::DeviceKey;

/// Что не получилось и может исправиться без события Windows.
#[derive(PartialEq, Eq, Hash)]
pub enum Problem {
    Scan,
    UnknownBus,
    Device(DeviceKey),
    /// Не удалась запись в устройство.
    Write(DeviceKey),
}

#[derive(Default)]
struct Attempts {
    failures: u32,
    /// `None`: повтор сейчас не запланирован.
    due: Option<Instant>,
}

#[derive(Default)]
pub struct Retries(HashMap<Problem, Attempts>);

fn delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 1,
        2..=5 => 1 << (failures - 1),
        _ => 30,
    })
}

impl Retries {
    /// Ближайший запланированный повтор.
    pub fn next(&self) -> Option<Instant> {
        self.0.values().filter_map(|a| a.due).min()
    }

    /// Планирует повтор. Неудача раньше срока (попытка по событию) расписание
    /// не сдвигает. `true`, если это первая неудача.
    pub fn fail(&mut self, problem: Problem, now: Instant) -> bool {
        let attempts = self.0.entry(problem).or_default();
        if attempts.due.is_some_and(|due| due > now) {
            return false;
        }
        attempts.failures = attempts.failures.saturating_add(1);
        attempts.due = Some(now + delay(attempts.failures));
        attempts.failures == 1
    }

    /// Снимает наступившие сроки перед попыткой.
    pub fn consume(&mut self, now: Instant) {
        for attempts in self.0.values_mut() {
            attempts.due = attempts.due.filter(|&due| due > now);
        }
    }

    /// Отменяет повтор, но помнит число неудач.
    pub fn pause(&mut self, problem: &Problem) {
        if let Some(attempts) = self.0.get_mut(problem) {
            attempts.due = None;
        }
    }

    pub fn forget(&mut self, problem: &Problem) {
        self.0.remove(problem);
    }

    /// Забывает устройства, которых больше нет в списке.
    pub fn keep_devices(&mut self, present: &[DeviceKey]) {
        self.0.retain(|problem, _| match problem {
            Problem::Device(key) | Problem::Write(key) => present.contains(key),
            _ => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule() {
        let mut retries = Retries::default();
        let mut now = Instant::now();
        for (attempt, seconds) in [1, 2, 4, 8, 16, 30, 30].into_iter().enumerate() {
            assert_eq!(retries.fail(Problem::Scan, now), attempt == 0);
            let due = now + Duration::from_secs(seconds);
            assert_eq!(retries.next(), Some(due));
            // неудача раньше срока ничего не меняет
            retries.fail(Problem::Scan, now);
            assert_eq!(retries.next(), Some(due));
            now = due;
            retries.consume(now);
            assert_eq!(retries.next(), None);
        }
    }

    #[test]
    fn pause_keeps_count_and_forget_resets_it() {
        let mut retries = Retries::default();
        let now = Instant::now();
        retries.fail(Problem::Scan, now);
        retries.pause(&Problem::Scan);
        assert_eq!(retries.next(), None);
        retries.fail(Problem::Scan, now);
        assert_eq!(retries.next(), Some(now + Duration::from_secs(2)));
        retries.forget(&Problem::Scan);
        assert_eq!(retries.next(), None);
        assert!(retries.fail(Problem::Scan, now));
    }
}
