use chrono::{Datelike, Days, NaiveDate};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Capture {
    pub files: BTreeMap<PathBuf, u64>,
    pub skipped: u64,
    #[serde(default)]
    pub free_bytes: Option<u64>,
}

#[derive(Clone)]
pub struct Growth {
    pub path: PathBuf,
    pub previous: Option<u64>,
    pub size: u64,
}

#[derive(Clone)]
pub struct Report {
    pub latest: NaiveDate,
    pub baseline: Option<NaiveDate>,
    pub added: u64,
    pub reduced: u64,
    pub missing: usize,
    pub skipped: u64,
    pub rows: Vec<Growth>,
    pub folders: Vec<(PathBuf, u64)>,
    pub total_bytes: u64,
}

fn directory(root: &Path, fast: bool) -> PathBuf {
    let mut digest = Sha256::new();
    for unit in std::os::windows::ffi::OsStrExt::encode_wide(root.as_os_str()) {
        digest.update(unit.to_le_bytes());
    }
    let mode = if fast { "fast" } else { "full" };
    crate::scanner::snapshot::snapshot_dir()
        .join("growth")
        .join(format!("{:x}-{mode}", digest.finalize()))
}

pub fn recorded(root: &Path, fast: bool, day: NaiveDate) -> bool {
    directory(root, fast)
        .join(format!("{day}.json.gz"))
        .is_file()
}

pub fn save(root: &Path, fast: bool, day: NaiveDate, capture: &Capture) -> io::Result<()> {
    write_capture(&directory(root, fast), day, capture)
}

fn write_capture(dir: &Path, day: NaiveDate, capture: &Capture) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(
        ".{}-{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        let mut encoder = GzEncoder::new(BufWriter::new(file), Compression::fast());
        serde_json::to_writer(&mut encoder, capture)?;
        let mut writer = encoder.finish()?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        fs::rename(&temp, dir.join(format!("{day}.json.gz")))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    if let Some(cutoff) = day.checked_sub_days(Days::new(60)) {
        for (old_day, path) in snapshots(dir)? {
            if old_day < cutoff {
                let _ = fs::remove_file(path);
            }
        }
    }
    if let Some(year_cutoff) = day.checked_sub_days(Days::new(365)) {
        for old_day in summary_dates(dir)? {
            if old_day < year_cutoff {
                let _ = fs::remove_file(summary_path(dir, old_day));
            }
        }
    }
    Ok(())
}

fn snapshots(dir: &Path) -> io::Result<BTreeMap<NaiveDate, PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(err),
    };
    let mut dates = BTreeMap::new();
    for entry in entries {
        let path = entry?.path();
        if let Some(stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".json.gz"))
            && let Ok(day) = NaiveDate::parse_from_str(stem, "%Y-%m-%d")
        {
            dates.insert(day, path);
        }
    }
    Ok(dates)
}

pub const PERIODS: [(u64, &str); 3] = [(1, "Daily"), (7, "Weekly"), (30, "Monthly")];

pub(crate) fn load_usage_capture(
    root: &Path,
    fast: bool,
) -> io::Result<Option<(bool, NaiveDate, Capture)>> {
    for mode in [fast, !fast] {
        let files = snapshots(&directory(root, mode))?;
        if let Some((&day, path)) = files.last_key_value() {
            return Ok(Some((mode, day, read_capture(path)?)));
        }
    }
    Ok(None)
}

pub fn load(root: &Path, fast: bool) -> io::Result<Option<(bool, Vec<Report>)>> {
    let preferred = snapshots(&directory(root, fast))?;
    if preferred.len() >= 2 {
        return load_reports(preferred).map(|reports| Some((fast, reports)));
    }
    let alternate = snapshots(&directory(root, !fast))?;
    if alternate.len() >= 2 || (preferred.is_empty() && !alternate.is_empty()) {
        return load_reports(alternate).map(|reports| Some((!fast, reports)));
    }
    if preferred.is_empty() {
        return Ok(None);
    }
    load_reports(preferred).map(|reports| Some((fast, reports)))
}

fn load_reports(dates: BTreeMap<NaiveDate, PathBuf>) -> io::Result<Vec<Report>> {
    let (&latest, path) = dates.last_key_value().ok_or(io::ErrorKind::NotFound)?;
    let current = read_capture(path)?;
    let mut reports: Vec<Report> = Vec::new();
    for (days, _) in PERIODS {
        let cutoff = latest
            .checked_sub_days(Days::new(days))
            .unwrap_or(NaiveDate::MIN);
        let baseline = dates
            .range(..=cutoff)
            .next_back()
            .or_else(|| dates.range(..latest).next());
        let day = baseline.map(|(&day, _)| day);
        if let Some(report) = reports.iter().find(|report| report.baseline == day) {
            reports.push(report.clone());
            continue;
        }
        let mut report = Report {
            latest,
            baseline: day,
            skipped: current.skipped,
            added: 0,
            reduced: 0,
            missing: 0,
            rows: Vec::new(),
            folders: Vec::new(),
            total_bytes: current.files.values().copied().fold(0, u64::saturating_add),
        };
        if let Some((_, path)) = baseline {
            compare(
                &read_capture(path)?,
                &current,
                &mut report,
                &Filter::default(),
            );
        } else {
            for (path, &size) in &current.files {
                report.rows.push(Growth {
                    path: path.clone(),
                    previous: None,
                    size,
                });
                if report.rows.len() == 40 {
                    retain_top(&mut report.rows);
                }
            }
            retain_top(&mut report.rows);
        }
        reports.push(report);
    }
    Ok(reports)
}

fn read_capture(path: &Path) -> io::Result<Capture> {
    Ok(serde_json::from_reader(BufReader::new(GzDecoder::new(
        File::open(path)?,
    )))?)
}

#[cfg(test)]
fn load_report(dir: &Path, days: u64) -> io::Result<Option<Report>> {
    let dates = snapshots(dir)?;
    if dates.is_empty() {
        return Ok(None);
    };
    Ok(load_reports(dates)?
        .into_iter()
        .zip(PERIODS)
        .find_map(|(report, (period, _))| (period == days).then_some(report)))
}

fn retain_top(rows: &mut Vec<Growth>) {
    let delta = |row: &Growth| row.size - row.previous.unwrap_or_default();
    rows.sort_unstable_by(|a, b| delta(b).cmp(&delta(a)).then_with(|| a.path.cmp(&b.path)));
    rows.truncate(20);
}

fn compare(old: &Capture, current: &Capture, report: &mut Report, filter: &Filter) {
    let mut folders = std::collections::HashMap::<PathBuf, u64>::new();
    report.skipped += old.skipped;
    let mut matched = 0;
    for (path, &size) in &current.files {
        let previous = old.files.get(path).copied();
        matched += usize::from(previous.is_some());
        let before = previous.unwrap_or_default();
        if size > before {
            if let Some(folder) = path.parent() {
                let bytes = folders.entry(folder.to_path_buf()).or_default();
                *bytes = bytes.saturating_add(size - before);
            }
            report.added = report.added.saturating_add(size - before);
            if filter.matches(path, size - before) {
                report.rows.push(Growth {
                    path: path.clone(),
                    previous,
                    size,
                });
            }
            if report.rows.len() == 40 {
                retain_top(&mut report.rows);
            }
        } else {
            report.reduced = report.reduced.saturating_add(before - size);
        }
    }
    report.missing = old.files.len() - matched;
    report.folders = folders.into_iter().collect();
    report
        .folders
        .sort_unstable_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
    report.folders.truncate(10);
    retain_top(&mut report.rows);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, atomic::AtomicBool};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "disk-management-test-{}-{}-{}",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap(),
                n
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_single_saved_scan_is_visible_in_every_period_without_inventing_growth() {
        let temp = TestDirectory::new();
        let day = NaiveDate::from_ymd_opt(2026, 11, 21).unwrap();
        let capture = Capture {
            files: BTreeMap::from([(PathBuf::from("large.bin"), 30)]),
            skipped: 0,
            ..Default::default()
        };
        write_capture(temp.path(), day, &capture).unwrap();

        for report in load_reports(snapshots(temp.path()).unwrap()).unwrap() {
            assert_eq!(report.latest, day);
            assert_eq!(report.baseline, None);
            assert_eq!(report.added, 0);
            assert_eq!(report.rows[0].path, PathBuf::from("large.bin"));
            assert_eq!(report.rows[0].size, 30);
        }
    }

    #[test]
    fn folder_scans_report_growth_for_each_period() {
        let temp = TestDirectory::new();
        let root = temp.path().join("files");
        let history = temp.path().join("history");
        fs::create_dir(&root).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 11, 21).unwrap();
        let scan = |days_ago| {
            let mut capture = Capture::default();
            let result = crate::scanner::files::scan_drive(
                &root,
                true,
                &Arc::new(AtomicBool::new(false)),
                Some(&mut capture),
                |_, _, _, _| {},
            );
            capture.skipped += result.skipped_entries;
            write_capture(&history, day - Days::new(days_ago), &capture).unwrap();
        };
        let grow = root.join("grow.bin");
        let shrink = root.join("shrink.bin");
        let missing = root.join("missing.bin");
        let added = root.join("new.bin");
        fs::write(&grow, [0; 10]).unwrap();
        fs::write(&shrink, [0; 20]).unwrap();
        fs::write(&missing, [0; 8]).unwrap();
        scan(30);
        fs::write(&grow, [0; 15]).unwrap();
        scan(7);
        fs::write(&grow, [0; 25]).unwrap();
        scan(1);
        fs::write(&grow, [0; 30]).unwrap();
        scan(0);
        fs::write(&grow, [0; 34]).unwrap();
        fs::write(&shrink, [0; 13]).unwrap();
        fs::remove_file(&missing).unwrap();
        fs::write(&added, [0; 11]).unwrap();
        scan(0);

        assert_eq!(snapshots(&history).unwrap().len(), 4);
        for (days, expected) in [(1, 20), (7, 30), (30, 35)] {
            let report = load_report(&history, days).unwrap().unwrap();
            assert_eq!(report.baseline, Some(day - Days::new(days)));
            assert_eq!(report.added, expected);
            assert_eq!(report.reduced, 7);
            assert_eq!(report.missing, 1);
            assert_eq!(
                report.rows[0].path,
                if days == 1 { &added } else { &grow }.as_path()
            );
            assert_eq!(report.skipped, 0);
        }
    }

    #[test]
    fn history_reports_available_dates_and_keeps_twenty_largest_changes() {
        let temp = TestDirectory::new();
        let latest = NaiveDate::from_ymd_opt(2026, 11, 21).unwrap();
        assert!(load_report(temp.path(), 7).unwrap().is_none());
        let baseline = latest - Days::new(3);
        write_capture(temp.path(), baseline, &Capture::default()).unwrap();
        assert!(
            load_report(temp.path(), 7)
                .unwrap()
                .unwrap()
                .baseline
                .is_none()
        );

        let capture = Capture {
            files: (1..=50)
                .map(|size| (PathBuf::from(size.to_string()), size))
                .collect(),
            skipped: 2,
            ..Default::default()
        };
        write_capture(temp.path(), latest, &capture).unwrap();
        for days in [1, 7, 30] {
            let report = load_report(temp.path(), days).unwrap().unwrap();
            assert_eq!(report.baseline, Some(baseline));
            assert_eq!(report.rows.len(), 20);
            assert_eq!(report.rows[0].size, 50);
            assert_eq!(report.rows[19].size, 31);
            assert_eq!(report.added, (1..=50).sum::<u64>());
            assert_eq!(report.skipped, 2);
        }
    }

    #[test]
    fn aggregate_series_groups_weekly_monthly_and_yearly_buckets() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        let gib = 1024 * 1024 * 1024u64;
        let pts = vec![
            GrowthPoint {
                date: NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
                used_bytes: 400 * gib,
                free_bytes: None,
            },
            GrowthPoint {
                date: NaiveDate::from_ymd_opt(2026, 6, 20).unwrap(),
                used_bytes: 490 * gib,
                free_bytes: None,
            },
            GrowthPoint {
                date: NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(),
                used_bytes: 580 * gib,
                free_bytes: None,
            },
            GrowthPoint {
                date: NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(),
                used_bytes: 598 * gib,
                free_bytes: None,
            },
            GrowthPoint {
                date: NaiveDate::from_ymd_opt(2026, 11, 28).unwrap(),
                used_bytes: 612 * gib,
                free_bytes: None,
            },
        ];

        let weekly = aggregate_series(&pts, GrowthTimeframe::Weekly, None, today);
        assert_eq!(weekly.points.len(), 2);
        assert_eq!(weekly.delta_bytes, Some((14 * gib) as i64));

        let monthly = aggregate_series(&pts, GrowthTimeframe::Monthly, None, today);
        assert_eq!(monthly.points.len(), 3);
        assert_eq!(monthly.delta_bytes, Some((32 * gib) as i64));

        let yearly = aggregate_series(&pts, GrowthTimeframe::Yearly, None, today);
        assert_eq!(yearly.points.len(), 3);
        assert_eq!(yearly.points[0].0, "Jan");
        assert_eq!(yearly.points[1].0, "Jun");
        assert_eq!(yearly.points[2].0, "Nov");
        assert_eq!(yearly.delta_bytes, Some((212 * gib) as i64));
    }

    #[test]
    fn detects_bloat_spikes_between_last_two_daily_summaries() {
        const GIB: u64 = 1 << 30;
        let prev = DailySummary {
            folders: BTreeMap::from([
                (PathBuf::from(r"C:\Steady"), 10 * GIB),
                (PathBuf::from(r"C:\SmallPct"), 100 * GIB),
                (PathBuf::from(r"C:\Spiked"), 10 * GIB),
                (PathBuf::from(r"C:\Shrank"), 20 * GIB),
            ]),
            ..Default::default()
        };
        let curr = DailySummary {
            folders: BTreeMap::from([
                (PathBuf::from(r"C:\Steady"), 11 * GIB),    // +1 GiB (< 5 GiB)
                (PathBuf::from(r"C:\SmallPct"), 106 * GIB), // +6 GiB (+6% < 25%)
                (PathBuf::from(r"C:\Spiked"), 18 * GIB),    // +8 GiB (+80% >= 25%)
                (PathBuf::from(r"C:\NewBloat"), 6 * GIB),   // new +6 GiB (+100%)
                (PathBuf::from(r"C:\Shrank"), 12 * GIB),    // shrank
            ]),
            ..Default::default()
        };

        let spikes = detect_bloat_spikes(&prev, &curr, 5 * GIB, 25.0);
        assert_eq!(spikes.len(), 2);
        assert_eq!(spikes[0].folder, PathBuf::from(r"C:\Spiked"));
        assert_eq!(spikes[0].delta_bytes, 8 * GIB);
        assert!((spikes[0].delta_pct - 80.0).abs() < 0.01);
        assert_eq!(spikes[1].folder, PathBuf::from(r"C:\NewBloat"));
        assert_eq!(spikes[1].delta_bytes, 6 * GIB);
        assert!((spikes[1].delta_pct - 100.0).abs() < 0.01);
    }
}

#[derive(Clone, Default)]
pub struct Filter {
    pub folder: String,
    pub extension: String,
    pub min_bytes: u64,
}

impl Filter {
    fn matches(&self, path: &Path, delta: u64) -> bool {
        delta >= self.min_bytes
            && (self.folder.is_empty() || crate::storage::inside(path, Path::new(&self.folder)))
            && (self.extension.is_empty()
                || path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case(self.extension.trim_start_matches('.'))
                    }))
    }
}

pub fn dates(root: &Path, fast: bool) -> io::Result<Vec<NaiveDate>> {
    Ok(snapshots(&directory(root, fast))?
        .into_keys()
        .rev()
        .collect())
}

pub fn range(
    root: &Path,
    fast: bool,
    start: Option<NaiveDate>,
    end: NaiveDate,
    filter: Filter,
) -> io::Result<Report> {
    let dates = snapshots(&directory(root, fast))?;
    let latest = read_capture(dates.get(&end).ok_or(io::ErrorKind::NotFound)?)?;
    let mut report = Report {
        latest: end,
        baseline: start,
        skipped: latest.skipped,
        added: 0,
        reduced: 0,
        missing: 0,
        rows: Vec::new(),
        folders: Vec::new(),
        total_bytes: latest.files.values().copied().fold(0, u64::saturating_add),
    };
    if let Some(start) = start {
        if start >= end {
            return Err(io::Error::other("Choose an earlier start date"));
        }
        let baseline = read_capture(dates.get(&start).ok_or(io::ErrorKind::NotFound)?)?;
        compare(&baseline, &latest, &mut report, &filter);
    } else {
        for (path, &size) in &latest.files {
            if filter.matches(path, size) {
                report.rows.push(Growth {
                    path: path.clone(),
                    previous: None,
                    size,
                });
                if report.rows.len() == 40 {
                    retain_top(&mut report.rows);
                }
            }
        }
        retain_top(&mut report.rows);
    }
    Ok(report)
}

#[derive(Default, Serialize, Deserialize)]
struct DailySummary {
    free: Option<u64>,
    #[serde(default)]
    total_bytes: u64,
    folders: BTreeMap<PathBuf, u64>,
    watched: BTreeMap<PathBuf, u64>,
    #[serde(default)]
    files: BTreeMap<PathBuf, u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrowthTimeframe {
    Weekly,
    Monthly,
    Yearly,
}

impl GrowthTimeframe {
    pub fn label(self) -> &'static str {
        match self {
            Self::Weekly => "Week",
            Self::Monthly => "Month",
            Self::Yearly => "Year",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrowthPoint {
    pub date: NaiveDate,
    pub used_bytes: u64,
    pub free_bytes: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct GrowthChartData {
    pub points: Vec<(String, u64, String)>,
    pub delta_bytes: Option<i64>,
    pub snapshot_count: usize,
}

fn summary_dates(dir: &Path) -> io::Result<Vec<NaiveDate>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut dates = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if let Some(stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".summary.json"))
            && let Ok(day) = NaiveDate::parse_from_str(stem, "%Y-%m-%d")
        {
            dates.push(day);
        }
    }
    dates.sort_unstable();
    Ok(dates)
}

pub fn load_series(root: &Path, fast: bool) -> io::Result<Vec<GrowthPoint>> {
    for mode in [fast, !fast] {
        let dir = directory(root, mode);
        let dates = summary_dates(&dir)?;
        if dates.is_empty() {
            continue;
        }
        let mut points = Vec::with_capacity(dates.len());
        for day in dates {
            if let Ok(bytes) = fs::read(summary_path(&dir, day))
                && let Ok(summary) = serde_json::from_slice::<DailySummary>(&bytes)
            {
                let folder_sum = summary.folders.values().copied().fold(0, u64::saturating_add);
                let used_bytes = summary.total_bytes.max(folder_sum);
                points.push(GrowthPoint {
                    date: day,
                    used_bytes,
                    free_bytes: summary.free,
                });
            }
        }
        if !points.is_empty() {
            return Ok(points);
        }
    }
    Ok(Vec::new())
}

pub fn aggregate_series(
    points: &[GrowthPoint],
    timeframe: GrowthTimeframe,
    current_used_bytes: Option<u64>,
    today: NaiveDate,
) -> GrowthChartData {
    let cutoff = match timeframe {
        GrowthTimeframe::Weekly => today.checked_sub_days(Days::new(7)).unwrap_or(NaiveDate::MIN),
        GrowthTimeframe::Monthly => today.checked_sub_days(Days::new(30)).unwrap_or(NaiveDate::MIN),
        GrowthTimeframe::Yearly => today.checked_sub_days(Days::new(365)).unwrap_or(NaiveDate::MIN),
    };
    let mut filtered: Vec<GrowthPoint> = points
        .iter()
        .filter(|p| p.date >= cutoff && p.date <= today)
        .cloned()
        .collect();
    if let Some(cur) = current_used_bytes
        && cur > 0
        && filtered.last().is_none_or(|last| last.date < today)
    {
        filtered.push(GrowthPoint {
            date: today,
            used_bytes: cur,
            free_bytes: None,
        });
    }

    let snapshot_count = points.iter().filter(|p| p.date >= cutoff && p.date <= today).count();
    let raw_delta = if filtered.len() >= 2 && snapshot_count >= 1 {
        let first = filtered.first().unwrap().used_bytes as i128;
        let last = filtered.last().unwrap().used_bytes as i128;
        Some((last - first).clamp(i64::MIN as i128, i64::MAX as i128) as i64)
    } else {
        None
    };

    let chart_points: Vec<(String, u64, String)> = match timeframe {
        GrowthTimeframe::Weekly => {
            let start_idx = filtered.len().saturating_sub(7);
            filtered[start_idx..]
                .iter()
                .map(|p| {
                    let lbl = p.date.format("%a").to_string();
                    let detail = format!(
                        "{} · {}",
                        p.date.format("%b %d"),
                        crate::models::format_bytes(p.used_bytes)
                    );
                    (lbl, p.used_bytes, detail)
                })
                .collect()
        }
        GrowthTimeframe::Monthly => {
            // Bucket into ~5-day intervals or show each saved day up to 8 points
            if filtered.len() <= 8 {
                filtered
                    .iter()
                    .map(|p| {
                        (
                            p.date.format("%b %d").to_string(),
                            p.used_bytes,
                            format!(
                                "{} · {}",
                                p.date.format("%b %d"),
                                crate::models::format_bytes(p.used_bytes)
                            ),
                        )
                    })
                    .collect()
            } else {
                let mut buckets: BTreeMap<i64, GrowthPoint> = BTreeMap::new();
                for p in &filtered {
                    let key = (p.date - cutoff).num_days() / 5;
                    buckets.insert(key, p.clone());
                }
                buckets
                    .into_values()
                    .map(|p| {
                        (
                            p.date.format("%b %d").to_string(),
                            p.used_bytes,
                            format!(
                                "{} · {}",
                                p.date.format("%b %d"),
                                crate::models::format_bytes(p.used_bytes)
                            ),
                        )
                    })
                    .collect()
            }
        }
        GrowthTimeframe::Yearly => {
            let mut by_month: BTreeMap<(i32, u32), GrowthPoint> = BTreeMap::new();
            for p in &filtered {
                by_month.insert((p.date.year(), p.date.month()), p.clone());
            }
            by_month
                .into_values()
                .map(|p| {
                    (
                        p.date.format("%b").to_string(),
                        p.used_bytes,
                        format!(
                            "{} {} · {}",
                            p.date.format("%b"),
                            p.date.year(),
                            crate::models::format_bytes(p.used_bytes)
                        ),
                    )
                })
                .collect()
        }
    };

    GrowthChartData {
        points: chart_points,
        delta_bytes: raw_delta,
        snapshot_count,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BloatSpike {
    pub folder: PathBuf,
    pub delta_bytes: u64,
    pub delta_pct: f32,
}

#[derive(Default)]
pub struct Trends {
    pub latest: Option<NaiveDate>,
    pub recurring: Vec<(PathBuf, usize, usize, u64)>,
    pub recurring_files: Vec<(PathBuf, usize, usize, u64)>,
    pub watch_alerts: Vec<(PathBuf, u64, u64)>,
    pub bloat_spikes: Vec<BloatSpike>,
    pub free_forecast: Option<(u64, f64)>,
}

fn detect_bloat_spikes(
    prev: &DailySummary,
    curr: &DailySummary,
    min_delta_bytes: u64,
    min_delta_pct: f32,
) -> Vec<BloatSpike> {
    let mut spikes = Vec::new();
    for (folder, &after) in &curr.folders {
        let before = prev.folders.get(folder).copied().unwrap_or(0);
        if after <= before {
            continue;
        }
        let delta_bytes = after - before;
        let delta_pct = if before > 0 {
            (delta_bytes as f32 / before as f32) * 100.0
        } else {
            100.0
        };
        if delta_bytes >= min_delta_bytes && delta_pct >= min_delta_pct {
            spikes.push(BloatSpike {
                folder: folder.clone(),
                delta_bytes,
                delta_pct,
            });
        }
    }
    spikes.sort_unstable_by(|a, b| {
        b.delta_bytes
            .cmp(&a.delta_bytes)
            .then_with(|| a.folder.cmp(&b.folder))
    });
    spikes.truncate(10);
    spikes
}

fn summary_path(dir: &Path, date: NaiveDate) -> PathBuf {
    dir.join(format!("{date}.summary.json"))
}

pub fn save_summary(root: &Path, fast: bool, date: NaiveDate, capture: &Capture) -> io::Result<()> {
    let watches: Vec<_> = crate::storage::preferences()
        .watch
        .into_iter()
        .filter(|watch| crate::storage::inside(&watch.folder, root))
        .collect();
    let total_bytes = capture.files.values().copied().fold(0, u64::saturating_add);
    let mut summary = DailySummary {
        free: capture.free_bytes,
        total_bytes,
        ..Default::default()
    };
    for watch in &watches {
        summary.watched.insert(watch.folder.clone(), 0);
    }
    let mut large = Vec::new();
    for (path, &size) in &capture.files {
        if size >= 1 << 20 {
            large.push((path, size));
            if large.len() == 200 {
                large.sort_unstable_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
                large.truncate(100);
            }
        }
        if let Ok(relative) = path.strip_prefix(root)
            && let Some(first) = relative.iter().next()
            && relative
                .parent()
                .is_some_and(|parent| !parent.as_os_str().is_empty())
        {
            let total = summary.folders.entry(root.join(first)).or_default();
            *total = total.saturating_add(size);
        }
        for watch in &watches {
            if crate::storage::inside(path, &watch.folder) {
                let total = summary.watched.get_mut(&watch.folder).unwrap();
                *total = total.saturating_add(size);
            }
        }
    }
    large.sort_unstable_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
    summary.files = large
        .into_iter()
        .take(100)
        .map(|(path, size)| (path.clone(), size))
        .collect();
    let dir = directory(root, fast);
    let final_path = summary_path(&dir, date);
    let temporary = dir.join(format!(
        ".summary-{}-{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    fs::write(&temporary, serde_json::to_vec(&summary)?)?;
    let result = fs::rename(&temporary, final_path);
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

pub fn trends(root: &Path, fast: bool) -> io::Result<Trends> {
    let dir = directory(root, fast);
    let dates = dates(root, fast)?;
    let mut trends = Trends::default();
    let Some(&latest) = dates.first() else {
        return Ok(trends);
    };
    let start = latest
        .checked_sub_days(Days::new(7))
        .unwrap_or(NaiveDate::MIN);
    let mut summaries = Vec::<(NaiveDate, DailySummary)>::new();
    for date in dates.into_iter().take_while(|&date| date >= start) {
        match fs::read(summary_path(&dir, date)) {
            Ok(bytes) => summaries.push((date, serde_json::from_slice(&bytes)?)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => (),
            Err(err) => return Err(err),
        }
    }
    summaries.reverse();
    let Some((last_date, last)) = summaries.last() else {
        return Ok(trends);
    };
    trends.latest = Some(*last_date);
    let (first_date, first) = &summaries[0];
    let mut gains = std::collections::HashMap::<&Path, (usize, u64)>::new();
    let mut file_gains = std::collections::HashMap::<&Path, (usize, u64)>::new();
    for pair in summaries.windows(2) {
        let old = &pair[0].1;
        for (path, &size) in &pair[1].1.files {
            if let Some(&before) = old.files.get(path)
                && size > before
            {
                let growth = file_gains.entry(path).or_default();
                growth.0 += 1;
                growth.1 = growth.1.saturating_add(size - before);
            }
        }
        for (folder, &size) in &pair[1].1.folders {
            if let Some(&before) = old.folders.get(folder)
                && size > before
            {
                let growth = gains.entry(folder).or_default();
                growth.0 += 1;
                growth.1 = growth.1.saturating_add(size - before);
            }
        }
    }
    trends.recurring = gains
        .into_iter()
        .filter(|(_, (count, _))| *count >= 2)
        .map(|(folder, (count, size))| (folder.to_path_buf(), count, summaries.len() - 1, size))
        .collect();
    trends
        .recurring
        .sort_unstable_by_key(|item| std::cmp::Reverse(item.3));
    trends.recurring.truncate(10);
    trends.recurring_files = file_gains
        .into_iter()
        .filter(|(_, (count, _))| *count >= 2)
        .map(|(path, (count, size))| (path.to_path_buf(), count, summaries.len() - 1, size))
        .collect();
    trends
        .recurring_files
        .sort_unstable_by_key(|item| std::cmp::Reverse(item.3));
    trends.recurring_files.truncate(10);
    let days = (*last_date - *first_date).num_days();
    let settings = crate::storage::preferences();
    if summaries.len() >= 2 {
        let prev = &summaries[summaries.len() - 2].1;
        let min_bytes = settings.auto_clean.bloat_spike_gib.saturating_mul(1 << 30);
        let min_pct = f32::from(settings.auto_clean.bloat_spike_pct);
        trends.bloat_spikes = detect_bloat_spikes(prev, last, min_bytes, min_pct);
    }
    if days > 0 {
        for watch in settings.watch {
            if let (Some(before), Some(after)) = (
                first.watched.get(&watch.folder),
                last.watched.get(&watch.folder),
            ) {
                let change = after.saturating_sub(*before);
                let threshold = watch.weekly_gib.saturating_mul(1 << 30);
                if change >= threshold {
                    trends.watch_alerts.push((watch.folder, change, threshold));
                }
            }
        }
    }
    if summaries.len() >= 3
        && days >= 3
        && let (Some(before), Some(after)) = (first.free, last.free)
        && before > after
    {
        let limit = settings.low_gib.saturating_mul(1 << 30);
        if limit > 0 && after > limit {
            let pace = (before - after) as f64 / days as f64;
            trends.free_forecast = Some((limit, (after - limit) as f64 / pace));
        }
    }
    Ok(trends)
}

pub fn save_audit(root: &Path, fast: bool, report: &crate::models::ScanReport) -> io::Result<()> {
    let dir = directory(root, fast);
    let temporary = dir.join(format!(
        ".audit-{}-{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    fs::write(&temporary, serde_json::to_vec(report)?)?;
    let result = fs::rename(&temporary, dir.join("latest-audit.json"));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

pub fn load_audit(root: &Path, fast: bool) -> io::Result<Option<crate::models::ScanReport>> {
    for mode in [fast, !fast] {
        match fs::read(directory(root, mode).join("latest-audit.json")) {
            Ok(bytes) => {
                let mut report: crate::models::ScanReport = serde_json::from_slice(&bytes)?;
                for item in &mut report.junk_items {
                    item.selected = false;
                }
                return Ok(Some(report));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => (),
            Err(err) => return Err(err),
        }
    }
    Ok(None)
}
