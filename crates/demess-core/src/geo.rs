//! Da coordinate a nomi di luoghi in italiano, senza internet.

use reverse_geocoder::ReverseGeocoder;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub city: String,
    pub region: String,
    pub country: String,
}

static GEO: LazyLock<ReverseGeocoder> = LazyLock::new(ReverseGeocoder::new);
static COUNTRIES: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| include_str!("../data/countries_it.csv").lines().filter_map(|l| l.split_once(',')).collect());

/// Grandi città: nome italiano, centro e raggio in km. Dentro il raggio vince la città
/// sul quartiere, che nell'elenco delle località è spesso più vicino.
const CITIES: &[(&str, f64, f64, f64)] = &[
    ("Roma", 41.893, 12.483, 12.0),
    ("Milano", 45.464, 9.190, 7.0),
    ("Torino", 45.070, 7.687, 6.0),
    ("Napoli", 40.852, 14.268, 6.0),
    ("Genova", 44.407, 8.934, 6.0),
    ("Firenze", 43.770, 11.256, 5.0),
    ("Venezia", 45.438, 12.327, 4.0),
    ("Bologna", 44.494, 11.343, 5.0),
    ("Palermo", 38.116, 13.361, 6.0),
    ("Bari", 41.117, 16.872, 5.0),
    ("Catania", 37.503, 15.087, 5.0),
    ("Verona", 45.438, 10.992, 5.0),
    ("Padova", 45.407, 11.876, 4.0),
    ("Mantova", 45.156, 10.791, 3.0),
    ("Siracusa", 37.075, 15.287, 4.0),
    ("Trieste", 45.650, 13.777, 5.0),
    ("Cagliari", 39.224, 9.121, 5.0),
    ("Parigi", 48.857, 2.352, 9.0),
    ("Londra", 51.507, -0.128, 15.0),
    ("Berlino", 52.520, 13.405, 13.0),
    ("Monaco di Baviera", 48.137, 11.576, 9.0),
    ("Vienna", 48.208, 16.373, 9.0),
    ("Zurigo", 47.377, 8.541, 6.0),
    ("Ginevra", 46.204, 6.143, 5.0),
    ("Barcellona", 41.386, 2.170, 7.0),
    ("Madrid", 40.417, -3.704, 10.0),
    ("Siviglia", 37.389, -5.984, 6.0),
    ("Lisbona", 38.722, -9.139, 7.0),
    ("Amsterdam", 52.370, 4.895, 7.0),
    ("Bruxelles", 50.850, 4.352, 7.0),
    ("Praga", 50.075, 14.437, 9.0),
    ("Budapest", 47.498, 19.040, 9.0),
    ("Atene", 37.984, 23.728, 7.0),
    ("Copenaghen", 55.676, 12.568, 7.0),
    ("Stoccolma", 59.329, 18.069, 8.0),
    ("Dublino", 53.350, -6.260, 7.0),
    ("Istanbul", 41.010, 28.978, 14.0),
    ("New York", 40.730, -73.980, 14.0),
    ("Tokyo", 35.682, 139.760, 14.0),
];

const REGIONS: &[(&str, &str)] = &[
    ("Aosta Valley", "Valle d'Aosta"),
    ("Apulia", "Puglia"),
    ("Latium", "Lazio"),
    ("Lombardy", "Lombardia"),
    ("Piedmont", "Piemonte"),
    ("Sardinia", "Sardegna"),
    ("Sicily", "Sicilia"),
    ("The Marches", "Marche"),
    ("Tuscany", "Toscana"),
    ("Friuli Venezia Giulia", "Friuli-Venezia Giulia"),
];

pub fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let (dla, dlo) = (la2 - la1, (b.1 - a.1).to_radians());
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    12_742.0 * h.sqrt().min(1.0).asin()
}

/// `None` in mezzo al mare o comunque lontano da ogni località nota.
pub fn lookup(at: (f64, f64)) -> Option<Place> {
    let found = GEO.search(at);
    let r = found.record;
    if km(at, (r.lat, r.lon)) > 80.0 {
        return None;
    }
    let big = CITIES.iter().find(|c| km(at, (c.1, c.2)) <= c.3).map(|c| c.0);
    let region = REGIONS.iter().find(|x| r.cc == "IT" && x.0 == r.admin1).map_or(r.admin1.as_str(), |x| x.1);
    Some(Place {
        city: big.unwrap_or(&r.name).to_string(),
        region: region.to_string(),
        country: COUNTRIES.get(r.cc.as_str()).copied().unwrap_or(&r.cc).to_string(),
    })
}

/// Il nome che descrive meglio un insieme di luoghi: città, altrimenti regione o paese.
pub fn summarize(places: &[Place]) -> Option<String> {
    let dominant = |key: fn(&Place) -> &String| {
        let mut n: HashMap<&String, usize> = HashMap::new();
        places.iter().filter(|p| !key(p).is_empty()).for_each(|p| *n.entry(key(p)).or_default() += 1);
        n.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0))).filter(|(_, c)| *c * 10 >= places.len() * 6)
    };
    [(|p| &p.city) as fn(&Place) -> &String, |p| &p.region, |p| &p.country]
        .into_iter()
        .find_map(dominant)
        .map(|(name, _)| name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn italian_names() {
        assert_eq!(lookup((44.3495, 9.1549)).unwrap().city, "Camogli");
        let p = lookup((41.9022, 12.4539)).unwrap();
        assert_eq!((p.city.as_str(), p.country.as_str() != ""), ("Roma", true));
        assert_eq!(lookup((41.8902, 12.4922)).unwrap().region, "Lazio");
        assert_eq!(lookup((48.8584, 2.2945)).unwrap().city, "Parigi");
        assert_eq!(lookup((0.0, -30.0)), None);
    }

    #[test]
    fn summary_climbs_from_city_to_region() {
        let sardinia: Vec<_> =
            [(39.22, 9.12), (40.56, 8.32), (41.13, 9.53), (40.92, 9.50)].iter().filter_map(|c| lookup(*c)).collect();
        assert_eq!(summarize(&sardinia).as_deref(), Some("Sardegna"));
        assert_eq!(summarize(&[]), None);
    }
}
