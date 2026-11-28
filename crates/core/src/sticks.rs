//! Диагностика стиков (SPEC, «Интерфейсы волны 5», 5.2). Только расчёт: в геймпад
//! ничего не пишется, в игры поправка не идёт.

/// Меньше отсчётов о покое ничего не говорит.
const REST_SAMPLES: usize = 30;
const SECTORS: usize = 36;
/// Отсчёты ближе к центру не относятся к движению по краю.
const EDGE: f32 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drift {
    Good,
    Slight,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestReport {
    pub samples: usize,
    pub offset: [f32; 2],
    pub drift: f32,
    pub noise: f32,
    pub verdict: Drift,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CircleReport {
    pub coverage: f32,
    pub average_radius: f32,
    pub error_percent: f32,
    pub sectors: Vec<f32>,
}

/// Ось от -1 до 1.
fn axis(value: u8) -> f32 {
    (f32::from(value) - 127.5) / 127.5
}

pub fn rest_report(samples: &[[u8; 2]]) -> Option<RestReport> {
    if samples.len() < REST_SAMPLES {
        return None;
    }
    // в f64: на длинной записи сумма f32 теряет точность
    let offset = [0, 1].map(|a| {
        let sum: f64 = samples.iter().map(|s| f64::from(axis(s[a]))).sum();
        (sum / samples.len() as f64) as f32
    });
    let drift = offset[0].hypot(offset[1]);
    let noise = samples
        .iter()
        .map(|s| (axis(s[0]) - offset[0]).hypot(axis(s[1]) - offset[1]))
        .fold(0.0, f32::max);
    let verdict = if drift < 0.05 {
        Drift::Good
    } else if drift < 0.12 {
        Drift::Slight
    } else {
        Drift::Bad
    };
    Some(RestReport {
        samples: samples.len(),
        offset,
        drift,
        noise,
        verdict,
    })
}

pub fn circle_report(samples: &[[u8; 2]]) -> Option<CircleReport> {
    let mut sectors = vec![0.0f32; SECTORS];
    for sample in samples {
        let (x, y) = (axis(sample[0]), axis(sample[1]));
        let radius = x.hypot(y);
        if radius < EDGE {
            continue;
        }
        let angle = y.atan2(x).to_degrees().rem_euclid(360.0);
        let at = ((angle / (360.0 / SECTORS as f32)) as usize).min(SECTORS - 1);
        sectors[at] = sectors[at].max(radius);
    }
    let filled: Vec<f32> = sectors.iter().copied().filter(|&r| r > 0.0).collect();
    if filled.is_empty() {
        return None;
    }
    let count = filled.len() as f32;
    Some(CircleReport {
        coverage: count / SECTORS as f32,
        average_radius: filled.iter().sum::<f32>() / count,
        error_percent: filled.iter().map(|r| (r - 1.0).abs() * 100.0).sum::<f32>() / count,
        sectors,
    })
}
