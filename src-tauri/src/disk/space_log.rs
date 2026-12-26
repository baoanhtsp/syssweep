//! Dung lượng trống của từng ổ theo ngày, để thấy ổ đang đầy dần hay vừa tụt.
//! Ghi khi mở SysSweep, mỗi ngày giữ số đo cuối. Chỉ có tên ổ và dung lượng.

use super::list_drives;
use crate::tr;
use crate::util::app_data_dir;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const KEEP_DAYS: usize = 400;

/// ngày `yyyy-mm-dd` → tên ổ → (trống, tổng)
type Log = BTreeMap<String, BTreeMap<String, (u64, u64)>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpacePoint {
    pub day: String,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceHistory {
    pub drive: String,
    pub total_bytes: u64,
    pub points: Vec<SpacePoint>,
    /// Còn khoảng bấy nhiêu ngày thì đầy, theo đà của 30 ngày gần nhất. `None`: không đầy dần, hoặc chưa đủ số đo.
    pub full_in_days: Option<u32>,
}

fn read(path: &Path) -> Log {
    fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write(path: &Path, log: &Log) -> Result<(), String> {
    let failed = |e: String| tr!("Không ghi được lịch sử dung lượng: {e}", "Could not save the space history: {e}");
    let temp = path.with_extension("tmp");
    fs::write(&temp, serde_json::to_string(log).map_err(|e| failed(e.to_string()))?)
        .and_then(|()| fs::rename(&temp, path))
        .map_err(|e| failed(e.to_string()))
}

fn add(log: &mut Log, day: String, drives: BTreeMap<String, (u64, u64)>) {
    log.insert(day, drives);
    while log.len() > KEEP_DAYS {
        log.pop_first();
    }
}

fn day_number(day: &str) -> Option<i64> {
    let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some(date.signed_duration_since(chrono::NaiveDate::default()).num_days())
}

/// Đường thẳng khớp nhất với các số đo trong 30 ngày cuối. Cần ít nhất 5 số đo trải trên 7 ngày.
fn days_until_full(points: &[SpacePoint]) -> Option<u32> {
    let last = day_number(&points.last()?.day)?;
    let recent: Vec<(f64, f64)> = points
        .iter()
        .filter_map(|p| Some(((day_number(&p.day)? - last) as f64, p.free_bytes as f64)))
        .filter(|(day, _)| *day >= -30.0)
        .collect();
    if recent.len() < 5 || recent[0].0 > -7.0 {
        return None;
    }
    let n = recent.len() as f64;
    let mean = |pick: fn(&(f64, f64)) -> f64| recent.iter().map(pick).sum::<f64>() / n;
    let (mx, my) = (mean(|p| p.0), mean(|p| p.1));
    let slope = recent.iter().map(|(x, y)| (x - mx) * (y - my)).sum::<f64>()
        / recent.iter().map(|(x, _)| (x - mx).powi(2)).sum::<f64>();
    let days = recent.last()?.1 / -slope;
    // Xa hơn một năm thì đoán không còn ý nghĩa
    (slope < 0.0 && days <= 365.0).then_some(days.round() as u32)
}

fn history(log: &Log) -> Vec<SpaceHistory> {
    let Some((_, now)) = log.last_key_value() else { return Vec::new() };
    now.iter()
        .map(|(drive, (_, total))| {
            let points: Vec<SpacePoint> = log
                .iter()
                // Ổ bị thay bằng ổ khác dung lượng thì số cũ không so được
                .filter_map(|(day, drives)| drives.get(drive).filter(|(_, t)| t == total).map(|(free, _)| (day, free)))
                .map(|(day, free)| SpacePoint { day: day.clone(), free_bytes: *free })
                .collect();
            SpaceHistory { drive: drive.clone(), total_bytes: *total, full_in_days: days_until_full(&points), points }
        })
        .collect()
}

pub fn space_history() -> Result<Vec<SpaceHistory>, String> {
    let path = app_data_dir()?.join("space-history.json");
    let mut log = read(&path);
    let drives = list_drives()?
        .into_iter()
        .filter(|d| d.total_bytes > 0)
        .map(|d| (d.letter, (d.free_bytes, d.total_bytes)))
        .collect();
    add(&mut log, chrono::Local::now().format("%Y-%m-%d").to_string(), drives);
    // Không ghi được thì vẫn cho xem số đang có
    let _ = write(&path, &log);
    Ok(history(&log))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn log(free: &[(&str, u64)]) -> Log {
        free.iter().map(|(day, gb)| (day.to_string(), BTreeMap::from([("C:".to_string(), (gb * GB, 500 * GB))]))).collect()
    }

    #[test]
    fn predicts_when_a_drive_fills_up() {
        let filling = log(&[("2026-12-01", 100), ("2026-12-05", 92), ("2026-12-10", 82), ("2026-12-15", 72), ("2026-12-21", 60)]);
        assert_eq!(history(&filling)[0].full_in_days, Some(30));
        let steady = log(&[("2026-12-01", 60), ("2026-12-05", 61), ("2026-12-10", 60), ("2026-12-15", 62), ("2026-12-21", 61)]);
        assert_eq!(history(&steady)[0].full_in_days, None);
        let too_new = log(&[("2026-12-20", 100), ("2026-12-21", 50)]);
        assert_eq!(history(&too_new)[0].full_in_days, None);
    }

    #[test]
    fn a_replaced_drive_starts_over_and_the_log_stays_small() {
        let mut swapped = log(&[("2026-12-01", 100)]);
        add(&mut swapped, "2026-12-02".into(), BTreeMap::from([("C:".to_string(), (900 * GB, 1000 * GB))]));
        assert_eq!(history(&swapped)[0].points.len(), 1);
        for n in 0..KEEP_DAYS + 50 {
            add(&mut swapped, format!("2027-{n:05}"), BTreeMap::new());
        }
        assert_eq!(swapped.len(), KEEP_DAYS);
    }
}
