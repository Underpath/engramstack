//! Artist pictures: MusicBrainz has none. TheAudioDB files artists under their MusicBrainz ID.

use super::client::{Client, FetchError};

/// A picture, and the page it came from.
pub struct Picture {
    pub url: String,
    pub page: String,
}

/// Who to credit for every picture.
pub const SOURCE: &str = "TheAudioDB";

impl Client {
    pub async fn picture(&self, mbid: &str) -> Result<Option<Picture>, FetchError> {
        let found = self.audiodb_artist(mbid).await?;
        let artist = &found["artists"][0];
        let Some(url) = artist["strArtistThumb"].as_str().filter(|u| !u.is_empty()) else {
            return Ok(None);
        };
        let id = artist["idArtist"].as_str().unwrap_or("");
        Ok(Some(Picture {
            url: url.to_string(),
            page: format!("https://www.theaudiodb.com/artist/{id}"),
        }))
    }
}
