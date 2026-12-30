//! PDF date parsing and ISO 8601 formatting per ISO 32000-1 §7.9.4.
//!
//! PHP equivalent: `Smalot\PdfParser\Element\ElementDate`.

use std::fmt;

/// A parsed PDF date/time value with timezone offset.
///
/// Formats in ISO 8601 (`YYYY-MM-DDTHH:MM:SS+HH:MM`, matching PHP's `DateTimeInterface::format('c')`).
///
/// PHP equivalent: `Smalot\PdfParser\Element\ElementDate`.
///
/// ```
/// use laravel_rust_pdf_parser_core::PdfDate;
///
/// let date = PdfDate::parse("D:20261215123045+01'00'").unwrap();
/// assert_eq!(date.to_string(), "2026-12-15T12:30:45+01:00");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PdfDate {
    /// Four-digit year.
    pub year: i32,
    /// Month (`1..=12`).
    pub month: u8,
    /// Day of month (`1..=31`).
    pub day: u8,
    /// Hour (`0..=23`).
    pub hour: u8,
    /// Minute (`0..=59`).
    pub minute: u8,
    /// Second (`0..=59`).
    pub second: u8,
    /// Timezone offset sign (`'+'` or `'-'`).
    pub tz_sign: char,
    /// Timezone offset hours (`0..=23`).
    pub tz_hour: u8,
    /// Timezone offset minutes (`0..=59`).
    pub tz_minute: u8,
}

impl PdfDate {
    /// Parses a PDF date string (`D:YYYY[MM[DD[HH[mm[SS[Z|±HH[']mm[']]]]]]]` or
    /// `D:M-D-YYYY[,] HH:MM:SS±HHMM`).
    ///
    /// Returns `None` if the input does not match a valid PDF date format.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        if !input.is_ascii() {
            return None;
        }
        let trimmed = input.trim();
        let body = trimmed.strip_prefix("D:")?;
        if body.is_empty() {
            return None;
        }

        if let Some(alt) = parse_alternate_mdy(body) {
            return Some(alt);
        }

        parse_compact_pdf_date(body)
    }
}

impl fmt::Display for PdfDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{:02}:{:02}",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.tz_sign,
            self.tz_hour,
            self.tz_minute,
        )
    }
}

fn parse_compact_pdf_date(body: &str) -> Option<PdfDate> {
    // Strip apostrophes (') and trailing whitespace.
    let cleaned: String = body.trim().chars().filter(|&c| c != '\'').collect();
    let bytes = cleaned.as_bytes();
    let len = bytes.len();

    // Valid lengths after stripping apostrophes: 4, 6, 8, 10, 12, 14, 15, 17, 18, 19.
    if !matches!(len, 4 | 6 | 8 | 10 | 12 | 14 | 15 | 17 | 18 | 19) {
        return None;
    }

    let year = parse_digits(&cleaned[0..4])? as i32;
    let month = if len >= 6 {
        parse_digits(&cleaned[4..6])? as u8
    } else {
        1
    };
    let day = if len >= 8 {
        parse_digits(&cleaned[6..8])? as u8
    } else {
        1
    };
    let hour = if len >= 10 {
        parse_digits(&cleaned[8..10])? as u8
    } else {
        0
    };
    let minute = if len >= 12 {
        parse_digits(&cleaned[10..12])? as u8
    } else {
        0
    };
    let second = if len >= 14 {
        parse_digits(&cleaned[12..14])? as u8
    } else {
        0
    };

    let (tz_sign, tz_hour, tz_minute) = if len <= 14 {
        ('+', 0u8, 0u8)
    } else {
        let tz_part = &cleaned[14..];
        parse_tz(tz_part)?
    };

    validate_date(
        year, month, day, hour, minute, second, tz_sign, tz_hour, tz_minute,
    )
}

fn parse_alternate_mdy(body: &str) -> Option<PdfDate> {
    // Format: M-D-YYYY[,] HH:MM:SS[Z|±HHMM|±HH:MM]
    let trimmed = body.trim();
    let (date_part, rest) = trimmed.split_once(' ')?;
    let date_part = date_part.trim_end_matches(',');
    let mut date_iter = date_part.split('-');
    let m_str = date_iter.next()?;
    let d_str = date_iter.next()?;
    let y_str = date_iter.next()?;
    if date_iter.next().is_some() || y_str.len() != 4 {
        return None;
    }
    let month = parse_digits(m_str)? as u8;
    let day = parse_digits(d_str)? as u8;
    let year = parse_digits(y_str)? as i32;

    let time_and_tz = rest.trim();
    if time_and_tz.len() < 8 {
        return None;
    }
    let time_part = &time_and_tz[0..8];
    let mut time_iter = time_part.split(':');
    let h_str = time_iter.next()?;
    let min_str = time_iter.next()?;
    let s_str = time_iter.next()?;
    if time_iter.next().is_some() {
        return None;
    }
    let hour = parse_digits(h_str)? as u8;
    let minute = parse_digits(min_str)? as u8;
    let second = parse_digits(s_str)? as u8;

    let tz_raw = time_and_tz[8..].trim();
    let (tz_sign, tz_hour, tz_minute) = if tz_raw.is_empty() {
        ('+', 0u8, 0u8)
    } else {
        let cleaned: String = tz_raw.chars().filter(|&c| c != ':' && c != '\'').collect();
        parse_tz(&cleaned)?
    };

    validate_date(
        year, month, day, hour, minute, second, tz_sign, tz_hour, tz_minute,
    )
}

fn parse_tz(tz: &str) -> Option<(char, u8, u8)> {
    match tz {
        "Z" | "z" | "Z0000" | "Z00" => Some(('+', 0, 0)),
        _ => {
            let mut chars = tz.chars();
            let sign = chars.next()?;
            if sign != '+' && sign != '-' {
                return None;
            }
            let rest = chars.as_str();
            match rest.len() {
                2 => Some((sign, parse_digits(rest)? as u8, 0)),
                4 => Some((
                    sign,
                    parse_digits(&rest[0..2])? as u8,
                    parse_digits(&rest[2..4])? as u8,
                )),
                _ => None,
            }
        }
    }
}

fn parse_digits(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok()
}

#[allow(clippy::too_many_arguments)]
fn validate_date(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    tz_sign: char,
    tz_hour: u8,
    tz_minute: u8,
) -> Option<PdfDate> {
    if !(1..=12).contains(&month) {
        return None;
    }
    let max_day = days_in_month(year, month);
    if day < 1 || day > max_day {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 || tz_hour > 23 || tz_minute > 59 {
        return None;
    }
    Some(PdfDate {
        year,
        month,
        day,
        hour,
        minute,
        second,
        tz_sign,
        tz_hour,
        tz_minute,
    })
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let is_leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if is_leap { 29 } else { 28 }
        }
        _ => 0,
    }
}
