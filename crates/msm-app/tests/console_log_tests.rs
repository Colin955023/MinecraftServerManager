use std::time::Instant;

use msm_app::console_log::{
    ConsoleLogBuffer, DEFAULT_HIGH_WATERMARK, LevelFilter, LogLevel, strip_ansi_codes,
};

fn generate_stress_lines(count: usize) -> Vec<String> {
    let mut lines = Vec::with_capacity(count);
    for i in 0..count {
        let line = match i % 10 {
            0 => format!(
                "\x1b[31m[11:00:00] [Server thread/ERROR]: 模擬異常 #{i} java.lang.IllegalStateException: tick lag\x1b[0m"
            ),
            2 | 6 => format!(
                "\x1b[33m[11:00:00] [Server thread/WARN]: Can't keep up! tick #{i} delayed\x1b[0m"
            ),
            9 => format!("\x1b[36m[11:00:00] [System] 監控快照 #{i}（記憶體正常）\x1b[0m"),
            _ => format!(
                "\x1b[32m[11:00:00] [Server thread/INFO]: Loaded chunk batch #{i} in region\x1b[0m"
            ),
        };
        lines.push(line);
    }
    lines
}

#[test]
fn strip_ansi_removes_color_sequences() {
    let raw = "\x1b[31m[ERROR]\x1b[0m 伺服器啟動失敗";
    assert_eq!(strip_ansi_codes(raw), "[ERROR] 伺服器啟動失敗");
}

#[test]
fn incremental_eviction_matches_full_filter_rebuild() {
    let mut buf = ConsoleLogBuffer::new(10);
    buf.set_filter(LevelFilter::Error, "tick");

    let mut lines = Vec::new();
    for i in 0..35 {
        if i % 3 == 0 {
            lines.push(format!("\x1b[31m[Server thread/ERROR]: tick #{i}\x1b[0m"));
        } else {
            lines.push(format!("\x1b[32m[Server thread/INFO]: chunk #{i}\x1b[0m"));
        }
    }
    buf.push_batch(&lines);

    assert_eq!(buf.all_entries().len(), 10);
    assert_eq!(buf.total_ingested(), 35);
    assert_eq!(buf.total_evicted(), 25);

    let expected: Vec<_> = buf
        .all_entries()
        .iter()
        .filter(|e| e.level == LogLevel::Error && e.text.to_ascii_lowercase().contains("tick"))
        .cloned()
        .collect();
    let actual: Vec<_> = buf.displayed_entries().iter().cloned().collect();
    assert_eq!(actual, expected);
}

#[test]
fn stress_test_50000_lines_with_filter_keeps_watermark() {
    let lines = generate_stress_lines(50_000);
    let mut buf = ConsoleLogBuffer::new(DEFAULT_HIGH_WATERMARK);
    buf.set_filter(LevelFilter::Error, "exception");

    let started = Instant::now();
    buf.push_batch(&lines);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;

    assert_eq!(buf.all_entries().len(), DEFAULT_HIGH_WATERMARK);
    assert_eq!(buf.total_ingested(), 50_000);
    // 50,000 行中每 10 行 1 筆 ERROR（含 Exception），保留最後 2,200 行內恰有 220 筆
    assert_eq!(buf.displayed_entries().len(), 220);
    assert!(elapsed_ms < 5_000.0, "壓測耗時過長：{elapsed_ms:.1} ms");
    eprintln!("stress_50k_elapsed_ms={elapsed_ms:.2}");
}
