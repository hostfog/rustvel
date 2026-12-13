//! Made-up data for seeders, factories and tests: names, emails, text, numbers, dates.
//!
//! ```ignore
//! json!({ "name": fake::name(), "email": fake::unique_email(), "bio": fake::paragraph() })
//! ```
//!
//! Not random enough for anything secret: use `rustvel::crypto` for tokens.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

const FIRST: &[&str] = &[
    "Aisha", "Amir", "Anna", "Ben", "Chloe", "Daniel", "Elena", "Ethan", "Fatima", "George", "Grace", "Harpreet",
    "Isla", "Jack", "Jasmine", "Kai", "Leo", "Lily", "Mia", "Mohammed", "Noah", "Olivia", "Oscar", "Priya", "Ravi",
    "Sara", "Simran", "Sofia", "Tom", "Yusuf", "Zara", "Arjun", "Hannah", "Lucas", "Maya", "Nina",
];
const LAST: &[&str] = &[
    "Ahmed", "Brown", "Clarke", "Davies", "Evans", "Garcia", "Gill", "Hall", "Hughes", "Jones", "Kaur", "Khan", "Lee",
    "Lewis", "Martin", "Mitchell", "Patel", "Roberts", "Robinson", "Sandhu", "Shah", "Singh", "Smith", "Taylor",
    "Thomas", "Walker", "White", "Williams", "Wilson", "Wright", "Young", "Nguyen",
];
const WORDS: &[&str] = &[
    "about", "above", "action", "after", "again", "answer", "basket", "before", "better", "bright", "build", "careful",
    "center", "change", "clear", "close", "common", "corner", "country", "daily", "early", "earth", "easy", "every",
    "field", "final", "follow", "forest", "friend", "garden", "gentle", "great", "happy", "harbour", "heavy", "honest",
    "island", "journey", "kitchen", "language", "large", "letter", "light", "little", "market", "middle", "minute",
    "modern", "morning", "music", "natural", "number", "ocean", "orange", "paper", "people", "picture", "planet",
    "quiet", "rapid", "river", "silver", "simple", "small", "spring", "station", "story", "street", "summer", "table",
    "today", "travel", "valley", "village", "water", "window", "winter", "wonder", "yellow", "young",
];
const CITIES: &[&str] = &[
    "London",
    "Manchester",
    "Birmingham",
    "Leeds",
    "Glasgow",
    "Edinburgh",
    "Bristol",
    "Cardiff",
    "Belfast",
    "Hayes",
    "Leicester",
    "Nottingham",
    "Sheffield",
    "Liverpool",
    "Oxford",
    "Cambridge",
    "York",
    "Brighton",
];
const COUNTRIES: &[&str] = &[
    "United Kingdom",
    "India",
    "Ireland",
    "France",
    "Germany",
    "Spain",
    "Canada",
    "Australia",
    "Japan",
    "Brazil",
    "Kenya",
    "Netherlands",
    "Italy",
    "Poland",
    "Portugal",
    "Sweden",
];
const STREETS: &[&str] = &[
    "High Street",
    "Station Road",
    "Church Lane",
    "Park Avenue",
    "Mill Road",
    "Victoria Road",
    "Green Lane",
    "King Street",
];
const COMPANY_ENDS: &[&str] = &["Ltd", "Group", "and Sons", "Partners", "Studio", "Labs", "Works"];

static SEED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static STATE: Cell<u64> = const { Cell::new(0) };
}

fn next() -> u64 {
    STATE.with(|s| {
        let mut x = s.get();
        if x == 0 {
            let fixed = SEED.load(Ordering::Relaxed);
            x = if fixed != 0 {
                fixed
            } else {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1);
                nanos ^ (&x as *const u64 as u64)
            } | 1;
        }
        // xorshift64*
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        s.set(x);
        x.wrapping_mul(0x2545F4914F6CDD1D)
    })
}

/// Makes the values repeat from run to run (on threads that haven't made any yet). For tests.
pub fn seed(value: u64) {
    SEED.store(value.max(1), Ordering::Relaxed);
    STATE.with(|s| s.set(0));
}

fn pick<'a>(list: &[&'a str]) -> &'a str {
    list[(next() % list.len() as u64) as usize]
}

fn capital(word: &str) -> String {
    let mut c = word.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A whole number from `min` to `max`, both included.
pub fn number(min: i64, max: i64) -> i64 {
    if max <= min {
        return min;
    }
    min + (next() % (max - min + 1) as u64) as i64
}

pub fn float(min: f64, max: f64) -> f64 {
    let unit = (next() >> 11) as f64 / (1u64 << 53) as f64;
    ((min + unit * (max - min)) * 100.0).round() / 100.0
}

pub fn boolean() -> bool {
    next() % 2 == 0
}

/// One of the given values.
pub fn element<T: Clone>(items: &[T]) -> T {
    items[(next() % items.len() as u64) as usize].clone()
}

pub fn first_name() -> String {
    pick(FIRST).to_string()
}

pub fn last_name() -> String {
    pick(LAST).to_string()
}

pub fn name() -> String {
    format!("{} {}", pick(FIRST), pick(LAST))
}

pub fn username() -> String {
    format!("{}{}", pick(FIRST).to_lowercase(), number(1, 999))
}

/// An address at `example.com`, a domain that never receives mail.
pub fn email() -> String {
    format!("{}.{}{}@example.com", pick(FIRST).to_lowercase(), pick(LAST).to_lowercase(), number(1, 99))
}

/// An email that won't repeat in this process, for unique columns.
pub fn unique_email() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}.{}{}@example.com",
        pick(FIRST).to_lowercase(),
        pick(LAST).to_lowercase(),
        COUNT.fetch_add(1, Ordering::Relaxed) + 1
    )
}

pub fn word() -> String {
    pick(WORDS).to_string()
}

pub fn words(n: usize) -> String {
    (0..n).map(|_| pick(WORDS)).collect::<Vec<_>>().join(" ")
}

/// A sentence of 6 to 12 words.
pub fn sentence() -> String {
    format!("{}.", capital(&words(number(6, 12) as usize)))
}

pub fn paragraph() -> String {
    (0..number(3, 6)).map(|_| sentence()).collect::<Vec<_>>().join(" ")
}

pub fn paragraphs(n: usize) -> Vec<String> {
    (0..n).map(|_| paragraph()).collect()
}

/// A short title: `Quiet River Market`.
pub fn title() -> String {
    (0..number(2, 5)).map(|_| capital(pick(WORDS))).collect::<Vec<_>>().join(" ")
}

pub fn slug() -> String {
    format!("{}-{}", words(number(2, 4) as usize).replace(' ', "-"), number(1, 9999))
}

pub fn company() -> String {
    format!("{} {}", pick(LAST), pick(COMPANY_ENDS))
}

pub fn city() -> String {
    pick(CITIES).to_string()
}

pub fn country() -> String {
    pick(COUNTRIES).to_string()
}

pub fn street_address() -> String {
    format!("{} {}", number(1, 250), pick(STREETS))
}

/// A UK-style postcode: `UB3 2QR`.
pub fn postcode() -> String {
    let letter = || (b'A' + (next() % 26) as u8) as char;
    format!("{}{}{} {}{}{}", letter(), letter(), number(1, 20), number(1, 9), letter(), letter())
}

/// A UK mobile number in the range Ofcom keeps for drama: `07700 900123`.
pub fn phone() -> String {
    format!("07700 900{:03}", number(0, 999))
}

pub fn url() -> String {
    format!("https://{}.example.com/{}", pick(WORDS), pick(WORDS))
}

pub fn hex_color() -> String {
    format!("#{:06x}", next() % 0x1000000)
}

pub fn uuid() -> String {
    let (a, b) = (next(), next());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:x}{:03x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        8 + (b >> 62),
        (b >> 48) & 0xfff,
        b & 0xffff_ffff_ffff
    )
}

/// A date in the last five years: `2024-07-19`.
pub fn date() -> String {
    datetime()[..10].to_string()
}

/// A date and time in the last five years, as stored in the database.
pub fn datetime() -> String {
    let now = crate::time::unix();
    crate::time::DateTime::from_unix(now - number(0, 5 * 365 * 86_400)).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        assert!(email().ends_with("@example.com"));
        assert_ne!(unique_email(), unique_email());
        assert!((10..=20).contains(&number(10, 20)));
        assert!(sentence().ends_with('.'));
        assert_eq!(uuid().len(), 36);
        assert_eq!(&uuid()[14..15], "4");
        assert_eq!(date().len(), 10);
        assert_eq!(hex_color().len(), 7);
        assert!(crate::time::DateTime::parse(&datetime()).is_some());
    }
}
