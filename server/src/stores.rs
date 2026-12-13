//! Where to buy a release: its own store page, else the artist's, else a search.

use reqwest::Url;
use serde::Serialize;

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Buy {
    pub store: &'static str,
    pub url: String,
    /// "release", "artist" or "search": how close to the thing wanted the link lands.
    pub to: &'static str,
}

/// The store an address belongs to, if it is one this app sends people to.
fn store(link: &str) -> Option<&'static str> {
    let url = Url::parse(link).ok()?;
    if url.scheme() != "https" && url.scheme() != "http" {
        return None;
    }
    match url.host_str()? {
        h if h == "bandcamp.com" || h.ends_with(".bandcamp.com") => Some("Bandcamp"),
        "www.qobuz.com" | "qobuz.com" | "open.qobuz.com" => Some("Qobuz"),
        _ => None,
    }
}

fn search(store: &str, artist: &str, title: &str) -> String {
    // The title is empty when the artist is what is being looked for.
    let what = format!("{artist} {title}").trim_end().to_string();
    if store == "Bandcamp" {
        let mut url = Url::parse("https://bandcamp.com/search").expect("a fixed address");
        url.query_pairs_mut()
            .append_pair("q", &what)
            .append_pair("item_type", "a");
        url.into()
    } else {
        let mut url =
            Url::parse("https://www.qobuz.com/us-en/search/albums").expect("a fixed address");
        url.path_segments_mut()
            .expect("an https address")
            .push(&what);
        url.into()
    }
}

pub fn links(release: &[String], artist_links: &[String], artist: &str, title: &str) -> Vec<Buy> {
    ["Bandcamp", "Qobuz"]
        .into_iter()
        .map(|name| {
            let of = |list: &[String]| list.iter().find(|l| store(l) == Some(name)).cloned();
            let (url, to) = match (of(release), of(artist_links)) {
                (Some(url), _) => (url, "release"),
                (None, Some(url)) => (url, "artist"),
                (None, None) => (search(name, artist, title), "search"),
            };
            Buy {
                store: name,
                url,
                to,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_link_wins() {
        let release = vec!["https://duo.bandcamp.com/album/one".to_string()];
        let artist = vec![
            "https://duo.bandcamp.com/".to_string(),
            "https://www.qobuz.com/gb-en/interpreter/duo/1".to_string(),
        ];
        let got = links(&release, &artist, "Duo", "One");
        assert_eq!((got[0].to, got[1].to), ("release", "artist"));
    }

    #[test]
    fn an_artist_is_searched_for_by_name_alone() {
        let got = links(&[], &[], "Duo", "");
        assert_eq!(got[1].url, "https://www.qobuz.com/us-en/search/albums/Duo");
    }

    #[test]
    fn look_alike_hosts_are_not_stores() {
        let bad = vec![
            "https://evilbandcamp.com/x".to_string(),
            "https://qobuz.com.evil.example/x".to_string(),
            "javascript:alert(1)".to_string(),
        ];
        let got = links(&bad, &[], "A & B/C", "D?");
        assert!(got.iter().all(|b| b.to == "search"));
        assert_eq!(
            got[1].url,
            "https://www.qobuz.com/us-en/search/albums/A%20&%20B%2FC%20D%3F"
        );
    }
}
