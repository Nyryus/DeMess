//! Quello che si può capire dal nome di un file o di una cartella.

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use std::sync::LazyLock;

/// Data trovata nel nome. `exact` è falso quando manca l'ora.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct NameDate {
    pub when: i64,
    pub exact: bool,
}

/// Le date sono "ora locale di dove è stata scattata la foto", salvate come se fossero UTC.
pub fn naive_ts(t: NaiveDateTime) -> i64 {
    t.and_utc().timestamp()
}

pub fn utc_to_local_ts(secs: i64) -> Option<i64> {
    Some(naive_ts(Local.timestamp_opt(secs, 0).single()?.naive_local()))
}

/// Scarta le date impossibili: orologi mai impostati (1970, 1980) e date nel futuro.
pub fn plausible(ts: i64) -> bool {
    const Y1985: i64 = 473_385_600;
    // Alcune fotocamere partono dalla mezzanotte del 1° gennaio 2000.
    const Y2000: i64 = 946_684_800;
    ts > Y1985 && ts != Y2000 && ts < Utc::now().timestamp() + 2 * 86_400
}

static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)(?:^|\D)
        (?P<y>(?:19|20)\d{2}) (?P<s>[-_.]?) (?P<m>0[1-9]|1[0-2]) [-_.]? (?P<d>0[1-9]|[12]\d|3[01])
        (?:
          (?:[-_.\ t]|\ at\ |\ (?:alle\ )?ore\ |\ alle\ )?
          (?P<h>[01]\d|2[0-3]|\d) [-_.:h]? (?P<mi>[0-5]\d) [-_.:m]? (?P<se>[0-5]\d)
          \d{0,3}(?:\D|$)
        )?",
    )
    .unwrap()
});
static AMPM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\d[\s\u{202f}]?([ap])m\b").unwrap());
static EPOCH_MS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\D)(1\d{12})(?:\D|$)").unwrap());

pub fn date_from_name(stem: &str) -> Option<NameDate> {
    if let Some(c) = DATE.captures(stem) {
        let n = |k: &str| c.name(k).and_then(|m| m.as_str().parse::<u32>().ok());
        let date = NaiveDate::from_ymd_opt(n("y")? as i32, n("m")?, n("d")?)?;
        if let (Some(mut h), Some(mi), Some(se)) = (n("h"), n("mi"), n("se")) {
            if let Some(a) = AMPM.captures(stem) {
                let pm = a[1].eq_ignore_ascii_case("p");
                h = h % 12 + if pm { 12 } else { 0 };
            }
            let when = naive_ts(date.and_hms_opt(h, mi, se)?);
            return plausible(when).then_some(NameDate { when, exact: true });
        }
        // Otto cifre seguite da altre cifre sono un numero di serie, non una data.
        let end = c.name("d")?.end();
        let digit_after = stem[end..].starts_with(|c: char| c.is_ascii_digit());
        if !(digit_after && c["s"].is_empty()) {
            let when = naive_ts(date.and_hms_opt(12, 0, 0)?);
            return plausible(when).then_some(NameDate { when, exact: false });
        }
    }
    let ms: i64 = EPOCH_MS.captures(stem)?[1].parse().ok()?;
    let when = utc_to_local_ts(ms / 1000)?;
    plausible(when).then_some(NameDate { when, exact: true })
}

static WHATSAPP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)-WA\d{4}|whatsapp").unwrap());
static SCREENSHOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)screen[ _-]?shot|schermata|cattura(?: di)? schermo|screenrecord").unwrap());

pub fn is_whatsapp(name: &str) -> bool {
    WHATSAPP.is_match(name)
}
pub fn is_screenshot(name: &str) -> bool {
    SCREENSHOT.is_match(name)
}

static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)^(?:
        [\d\s._-]*
        | \d{3}[a-z_]{3,5}\d* | \d{3}_\d{4}
        | dcim | camera(?:\ roll)? | rullino.* | img.* | images? | immagini.* | pictures? | photos?(?:\ from\ \d+)?
        | foto(?:grafie|camera)? (?:\ (?:da\ |di\ |del\ )?(?:\d+|telefono|cellulare|google|varie|vecchie|nuove|backup))*
        | varie | vari | misc | altro | altre | download(?:s)? | scaricati | desktop | documenti | documents | temp | tmp
        | nuova\ cartella.* | new\ folder.* | senza\ titolo.* | untitled.*
        | back[-_\ ]?up.* | telefono.* | cellulare.* | phone.* | iphone.* | ipad.* | samsung.* | galaxy.* | huawei.*
        | xiaomi.* | pixel.* | android.* | sd(?:\ ?card)?.* | usb.* | takeout.* | google\ (?:foto|photos?).* | icloud.* | onedrive.* | dropbox.*
        | lenovo.* | redmi.* | poco\ [a-z]?\d.* | oneplus.* | oppo.* | realme.* | motorola.* | moto\ [a-z]\d*(?:\ .*)? | nokia.* | honor.*
        | web | internet | screen[-_\ ]?record(?:er|ings?)? | registrazion[ei]\ (?:dello\ )?schermo
        | whatsapp.* | telegram.* | instagram | facebook | messenger | signal | screenshots? | schermate | sent | private
        | da\ (?:ordinare|sistemare|dividere).* | to\ sort.* | media | gallery | galleria | album | upload.* | [a-z]:? | users | home
        )$",
    )
    .unwrap()
});

/// Nome di cartella che dice qualcosa sul contenuto ("Matrimonio Anna"), non "DCIM" o "Backup".
pub fn meaningful_folder(name: &str) -> bool {
    let n = name.trim();
    n.chars().filter(|c| c.is_alphabetic()).count() >= 3 && !GENERIC.is_match(n)
}

/// La cartella si chiama come il telefono o la fotocamera `camera` ("POCO F2 Pro").
pub fn is_device(folder: &str, camera: &str) -> bool {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let f = plain(folder);
    f.chars().count() >= 3 && plain(camera).contains(&f)
}

static LEADING_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:19|20)\d{2}(?:[-_. ]?\d{2}){0,2}\b[\s_.-]*").unwrap());

/// "2023-05 Camogli" diventa "camogli", per confrontare nomi di album e cartelle.
pub fn bare_title(name: &str) -> String {
    LEADING_DATE.replace(name.trim(), "").trim().to_lowercase()
}

pub fn has_leading_year(name: &str) -> bool {
    LEADING_DATE.is_match(name.trim())
}

pub fn ymd(ts: i64) -> (i32, u32, u32) {
    let d = chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default();
    (d.year(), d.month(), d.day())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
        naive_ts(NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, s).unwrap())
    }

    #[test]
    fn dates_with_time() {
        let t = at(2023, 5, 14, 18, 12, 33);
        for n in [
            "IMG_20230514_181233",
            "PXL_20230514_181233123",
            "PXL_20230514_181233123.PORTRAIT",
            "20230514_181233",
            "20230514181233",
            "Screenshot_2023-05-14-18-12-33-123_com.app",
            "Schermata 2023-05-14 alle 18.12.33",
            "WhatsApp Image 2023-05-14 at 18.12.33",
            "WhatsApp Image 2023-05-14 at 6.12.33 PM",
            "Immagine WhatsApp 2023-05-14 ore 18.12.33",
            "signal-2023-05-14-18-12-33-123",
            "VID_20230514_181233",
            "IMG_20230514_181233_1",
        ] {
            assert_eq!(date_from_name(n), Some(NameDate { when: t, exact: true }), "{n}");
        }
    }

    #[test]
    fn dates_without_time() {
        let t = at(2023, 5, 14, 12, 0, 0);
        for n in ["IMG-20230514-WA0001", "2023-05-14 compleanno", "foto 2023.05.14", "20230514"] {
            assert_eq!(date_from_name(n), Some(NameDate { when: t, exact: false }), "{n}");
        }
    }

    #[test]
    fn not_dates() {
        for n in ["DSC_0123", "IMG_4821", "20231399", "201205061234567890123", "P1010022", "19700101_000000", "20991231"] {
            assert_eq!(date_from_name(n), None, "{n}");
        }
    }

    #[test]
    fn epoch_names() {
        let d = date_from_name("FB_IMG_1684080753123").unwrap();
        assert!((d.when - 1_684_080_753).abs() <= 14 * 3600);
    }

    #[test]
    fn folders() {
        for n in ["Matrimonio Anna", "2023-05 Camogli", "Sardegna 2019", "Festa di laurea", "Pixar museo", "Poco prima di Natale", "Motoraduno", "Moto Guzzi"] {
            assert!(meaningful_folder(n), "{n}");
        }
        for n in ["DCIM", "100APPLE", "Camera", "2023", "2023-05", "Backup telefono", "Nuova cartella (2)", "Foto varie", "WhatsApp Images", "Photos from 2019", "100_0423", "Lenovo P2a42", "POCO F2 Pro", "Moto G5 Plus", "ScreenRecorder", "Web"] {
            assert!(!meaningful_folder(n), "{n}");
        }
        assert!(is_device("Poco F2-Pro", "Xiaomi POCO F2 Pro") && is_device("Canon", "Canon EOS 80D"));
        assert!(!is_device("Matrimonio Anna", "Xiaomi POCO F2 Pro") && !is_device("F2", "Xiaomi POCO F2 Pro"));
        assert_eq!(bare_title("2023-05 Camogli"), "camogli");
        assert_eq!(bare_title("2023-05-14 Camogli"), "camogli");
        assert_eq!(bare_title("Camogli"), "camogli");
    }
}
