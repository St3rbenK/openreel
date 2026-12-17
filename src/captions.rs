//! Caption helpers inspired by OpenCut's caption module (MIT):
//! SubRip parsing/writing, style palette and caption positions.
//! Captions live on the `TrackId::Caption` lane as text clips.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionPosition {
    Top,
    Middle,
    Bottom,
}

impl CaptionPosition {
    pub const ALL: [Self; 3] = [Self::Top, Self::Middle, Self::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Topo",
            Self::Middle => "Meio",
            Self::Bottom => "Base",
        }
    }

    pub fn y(self) -> f64 {
        match self {
            Self::Top => 0.12,
            Self::Middle => 0.5,
            Self::Bottom => 0.86,
        }
    }

    pub fn from_y(y: f64) -> Self {
        if y < 0.3 {
            Self::Top
        } else if y < 0.68 {
            Self::Middle
        } else {
            Self::Bottom
        }
    }
}

/// Text colors offered in the caption style picker (#RRGGBB).
pub const CAPTION_COLORS: [&str; 8] = [
    "#ffffff", "#000000", "#ffd60a", "#ff453a", "#32d74b", "#0a84ff", "#bf5af2", "#ff9f0a",
];

/// mm:ss.cc for compact lists in the browser/inspector.
pub fn format_timestamp(seconds: f64) -> String {
    let total = (seconds.max(0.0) * 100.0).round() as u64;
    format!(
        "{:02}:{:02}.{:02}",
        total / 6000,
        (total / 100) % 60,
        total % 100
    )
}

pub mod srt {
    /// Parses SubRip text into (start, end, text) cues. Malformed blocks are skipped.
    pub fn parse(input: &str) -> Vec<(f64, f64, String)> {
        let input = input.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        input
            .split("\n\n")
            .filter_map(|block| {
                let mut lines = block
                    .lines()
                    .map(str::trim_end)
                    .skip_while(|l| l.is_empty());
                let mut line = lines.next()?;
                if !line.contains("-->") {
                    line = lines.next()?;
                }
                let (start, end) = line.split_once("-->")?;
                let start = parse_time(start.trim())?;
                let end = parse_time(end.split_whitespace().next()?)?;
                let text = lines.collect::<Vec<_>>().join("\n");
                (!text.trim().is_empty()).then_some((start, end.max(start), text))
            })
            .collect()
    }

    fn parse_time(value: &str) -> Option<f64> {
        let (clock, millis) = value.split_once([',', '.']).unwrap_or((value, "0"));
        let mut parts = clock.split(':').rev();
        let seconds: f64 = parts.next()?.trim().parse().ok()?;
        let minutes: f64 = parts.next().unwrap_or("0").trim().parse().ok()?;
        let hours: f64 = parts.next().unwrap_or("0").trim().parse().ok()?;
        let millis: f64 = format!("0.{}", millis.trim()).parse().ok()?;
        Some(hours * 3600.0 + minutes * 60.0 + seconds + millis)
    }

    pub fn format_time(seconds: f64) -> String {
        let millis = (seconds.max(0.0) * 1000.0).round() as u64;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            millis / 3_600_000,
            (millis / 60_000) % 60,
            (millis / 1000) % 60,
            millis % 1000
        )
    }

    pub fn write<'a>(cues: impl Iterator<Item = (f64, f64, &'a str)>) -> String {
        let mut out = String::new();
        for (index, (start, end, text)) in cues.enumerate() {
            out.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                index + 1,
                format_time(start),
                format_time(end),
                text
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_round_trip() {
        let cues = vec![(0.5, 2.25, "Olá mundo"), (3.0, 4.0, "Segunda linha")];
        let text = srt::write(cues.iter().map(|(a, b, t)| (*a, *b, *t)));
        let parsed = srt::parse(&text);
        assert_eq!(parsed.len(), 2);
        assert!((parsed[0].0 - 0.5).abs() < 1e-6);
        assert!((parsed[0].1 - 2.25).abs() < 1e-6);
        assert_eq!(parsed[0].2, "Olá mundo");
        assert_eq!(parsed[1].2, "Segunda linha");
    }

    #[test]
    fn caption_positions_map_to_y() {
        assert_eq!(
            CaptionPosition::from_y(CaptionPosition::Top.y()),
            CaptionPosition::Top
        );
        assert_eq!(
            CaptionPosition::from_y(CaptionPosition::Middle.y()),
            CaptionPosition::Middle
        );
        assert_eq!(
            CaptionPosition::from_y(CaptionPosition::Bottom.y()),
            CaptionPosition::Bottom
        );
    }
}
