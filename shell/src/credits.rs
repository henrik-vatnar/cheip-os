//! Who helps make Cheip OS (credits.json, built in): at the bottom of each
//! app's info page and in Settings > About

#[derive(serde::Deserialize)]
pub struct Person {
    pub who: String,
    pub did: String,
    #[serde(default)]
    pub apps: Vec<String>,
}

#[derive(serde::Deserialize)]
struct File {
    people: Vec<Person>,
}

pub fn people() -> Vec<Person> {
    serde_json::from_str::<File>(include_str!("../credits.json")).map(|f| f.people).unwrap_or_default()
}

/// The GitHub names of the people who worked on this app, in order
pub fn app(id: &str) -> Vec<String> {
    people().into_iter().filter(|p| p.apps.iter().any(|a| a == id)).map(|p| p.who).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn credits_read() {
        let p = super::people();
        assert!(!p.is_empty(), "credits.json does not parse");
        assert!(p.iter().all(|p| !p.who.is_empty() && !p.did.is_empty()));
        assert_eq!(super::app("remote"), vec!["XerlB".to_string()]);
    }
}
