//! Number formatting: decimal comma in Turkish, decimal point in English.
//! Percent sign before the number in Turkish ("%12", as Task Manager writes it), after it in English.

pub fn pct(v: Option<f32>) -> String {
    match v {
        Some(v) if crate::i18n::is_en() => format!("{:.0}%", v),
        Some(v) => format!("%{:.0}", v),
        None => "–".into(),
    }
}

pub fn temp(v: Option<f32>) -> String {
    match v {
        Some(v) => format!("{:.0}°", v),
        None => "–".into(),
    }
}

fn comma(s: String) -> String {
    // Turkish uses a decimal comma.
    if crate::i18n::is_en() {
        return s;
    }
    s.replace('.', ",")
}

/// bytes/second → "180 KB/s", "2,4 MB/s", "112 MB/s"
pub fn rate(v: Option<f64>) -> String {
    let Some(b) = v else { return "–".into() };
    let kb = b / 1024.0;
    if kb < 1000.0 {
        return format!("{:.0} KB/s", kb);
    }
    let mb = kb / 1024.0;
    if mb < 100.0 {
        comma(format!("{:.1} MB/s", mb))
    } else if mb < 1000.0 {
        format!("{:.0} MB/s", mb)
    } else {
        comma(format!("{:.1} GB/s", mb / 1024.0))
    }
}

pub fn gb(bytes: u64) -> String {
    comma(format!("{:.1}", bytes as f64 / (1024.0 * 1024.0 * 1024.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates() {
        assert_eq!(rate(Some(0.0)), "0 KB/s");
        assert_eq!(rate(Some(180.0 * 1024.0)), "180 KB/s");
        assert_eq!(rate(Some(2.4 * 1024.0 * 1024.0)), "2,4 MB/s");
        assert_eq!(rate(Some(112.0 * 1024.0 * 1024.0)), "112 MB/s");
        assert_eq!(rate(None), "–");
    }

    #[test]
    fn percents_and_temps() {
        assert_eq!(pct(Some(12.4)), "%12");
        assert_eq!(temp(Some(54.6)), "55°");
        assert_eq!(gb(19_500_000_000), "18,2");
    }
}
