//! Fechas sin dependencias: ISO 8601 con zona horaria ⇄ segundos Unix (calendario gregoriano proléptico).

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

fn num(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `YYYY-MM-DDTHH:MM[:SS][Z|±HH:MM]`. Sin zona, se usa `offset_min` (zona de la persona).
#[must_use]
pub fn parse_iso8601(s: &str, offset_min: i32) -> Option<u64> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', ' '])?;
    let mut dp = date.split('-');
    let (y, mo, d) = (num(dp.next()?)?, num(dp.next()?)?, num(dp.next()?)?);
    if dp.next().is_some()
        || !(1..=12).contains(&mo)
        || !(1..=31).contains(&d)
        || !(1970..=9999).contains(&y)
    {
        return None;
    }
    let (time, off) = if let Some(t) = rest.strip_suffix('Z') {
        (t, 0)
    } else if let Some(i) = rest.rfind(['+', '-']) {
        let (t, z) = rest.split_at(i);
        let sign = if z.starts_with('-') { -1 } else { 1 };
        let (zh, zm) = z[1..].split_once(':').unwrap_or((&z[1..], "00"));
        let (zh, zm) = (num(zh)?, num(zm)?);
        if zh > 14 || zm > 59 {
            return None;
        }
        (t, sign * (zh * 60 + zm))
    } else {
        (rest, i64::from(offset_min))
    };
    let mut tp = time.split(':');
    let (h, mi) = (num(tp.next()?)?, num(tp.next()?)?);
    let sec = match tp.next() {
        Some(x) => num(x.split('.').next()?)?,
        None => 0,
    };
    if tp.next().is_some() || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    // Rechaza fechas imposibles como el 31 de febrero.
    if civil_from_days(days) != (y, mo, d) {
        return None;
    }
    let t = days * 86_400 + h * 3600 + mi * 60 + sec - off * 60;
    u64::try_from(t).ok()
}

fn parts(unix: u64, offset_min: i32) -> (i64, i64, i64, i64, i64) {
    let t = unix as i64 + i64::from(offset_min) * 60;
    let (y, m, d) = civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    (y, m, d, s / 3600, (s % 3600) / 60)
}

/// ISO 8601 local con zona, p. ej. `2026-12-30T15:04:00-05:00` (lo que ve el modelo como «ahora»).
#[must_use]
pub fn format_iso_local(unix: u64, offset_min: i32) -> String {
    let (y, m, d, h, mi) = parts(unix, offset_min);
    let sign = if offset_min < 0 { '-' } else { '+' };
    let o = offset_min.unsigned_abs();
    format!(
        "{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:00{sign}{:02}:{:02}",
        o / 60,
        o % 60
    )
}

const MESES: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

/// Texto legible en español, p. ej. `29 de diciembre de 2026 a las 18:00`.
#[must_use]
pub fn format_local(unix: u64, offset_min: i32) -> String {
    let (y, m, d, h, mi) = parts(unix, offset_min);
    format!(
        "{d} de {} de {y} a las {h:02}:{mi:02}",
        MESES[(m - 1) as usize]
    )
}
