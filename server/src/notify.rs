//! Telling people about new releases: by push to addresses they give, and by their feed.
//!
//! A release is noted once per person, and marked as delivered per channel only after the
//! other end has accepted it, so a failure is retried and a success is never repeated.

use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::{Url, redirect};
use serde_json::json;
use sqlx::FromRow;

use crate::{AppState, api};

/// More than this many at once go as one summary.
const SINGLY: usize = 5;
const LISTED: usize = 20;
const EVERY: Duration = Duration::from_secs(60);

#[derive(FromRow, Clone)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    pub kind: Option<String>,
    pub found_at: DateTime<Utc>,
}

pub struct Target {
    pub kind: String,
    pub url: String,
    pub token: Option<String>,
    pub link_base: String,
}

/// An address this app may post to. The error is safe to show.
pub fn address(input: &str) -> Result<Url, &'static str> {
    let url = Url::parse(input.trim()).map_err(|_| "That is not a web address.")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("The address must start with http:// or https://.");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the sign-in out of the address.");
    }
    Ok(url)
}

/// An ntfy topic address split into the server and the topic.
pub fn ntfy_topic(url: &Url) -> Option<(Url, String)> {
    let topic = url.path_segments()?.rfind(|s| !s.is_empty())?.to_string();
    let mut server = url.clone();
    server.path_segments_mut().ok()?.pop_if_empty().pop();
    server.set_query(None);
    server.set_fragment(None);
    Some((server, topic))
}

fn line(item: &Item) -> String {
    format!("{}: {}", item.artist, item.title)
}

fn detail(item: &Item) -> String {
    [item.kind.as_deref(), item.date.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
}

fn summary(items: &[Item]) -> String {
    let mut lines: Vec<String> = items.iter().take(LISTED).map(line).collect();
    if items.len() > LISTED {
        lines.push(format!("and {} more", items.len() - LISTED));
    }
    lines.join("\n")
}

fn client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .redirect(redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .user_agent("Engramstack")
        .build()
}

/// Errors never quote the address, which may be secret.
async fn post(req: reqwest::RequestBuilder) -> Result<(), String> {
    match req.send().await {
        Ok(res) if res.status().is_success() => Ok(()),
        Ok(res) => Err(format!("The address answered {}.", res.status().as_u16())),
        Err(_) => Err("Could not reach the address.".into()),
    }
}

async fn publish(
    target: &Target,
    title: &str,
    message: &str,
    click: &str,
    items: &[Item],
) -> Result<(), String> {
    let http = client().map_err(|_| "Could not start a connection.".to_string())?;
    let url = address(&target.url).map_err(str::to_string)?;
    let request = match target.kind.as_str() {
        "ntfy" => {
            // Sent as JSON, since headers cannot carry most titles.
            let (server, topic) = ntfy_topic(&url).ok_or("The address needs a topic.")?;
            let req = http.post(server).json(&json!({
                "topic": topic, "title": title, "message": message, "click": click,
            }));
            match &target.token {
                Some(token) => req.bearer_auth(token),
                None => req,
            }
        }
        "discord" => http.post(url).json(&json!({
            "content": format!("**{title}**\n{message}\n<{click}>")
                .chars().take(1900).collect::<String>(),
            // Titles come from a public database; none of them may ping anyone.
            "allowed_mentions": { "parse": [] },
        })),
        _ => {
            let releases: Vec<_> = items
                .iter()
                .map(|i| {
                    json!({
                        "artist": i.artist, "title": i.title, "type": i.kind, "date": i.date,
                        "url": format!("{}/releases/{}", target.link_base, i.id),
                        "musicbrainz": format!("https://musicbrainz.org/release-group/{}", i.id),
                    })
                })
                .collect();
            http.post(url).json(&json!({
                "title": title, "message": message, "url": click, "releases": releases,
            }))
        }
    };
    post(request).await
}

/// Sends a message so someone can see that an address works.
pub async fn test(target: &Target) -> Result<(), String> {
    publish(
        target,
        "Engramstack",
        "Notifications will arrive here.",
        &format!("{}/new", target.link_base),
        &[],
    )
    .await
}

/// Notes what has newly become worth telling each person.
async fn collect(state: &AppState) -> anyhow::Result<()> {
    let users: Vec<i64> = sqlx::query_scalar("SELECT id FROM users")
        .fetch_all(&state.db)
        .await?;
    for user in users {
        let fresh = api::announceable(state, user).await?;
        sqlx::query(
            "INSERT INTO notifications (user_id, release_group_id) \
             SELECT $1, unnest($2::text[]) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(fresh)
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

#[derive(FromRow)]
struct Channel {
    id: i64,
    user_id: i64,
    kind: String,
    url: Vec<u8>,
    token: Option<Vec<u8>>,
    link_base: String,
    created_at: DateTime<Utc>,
    failures: i32,
}

pub const ITEMS: &str = "SELECT g.id, g.title, g.artist_credit AS artist, \
    g.first_release_date AS date, g.primary_type AS kind, n.found_at \
    FROM notifications n JOIN mb_release_groups g ON g.id = n.release_group_id";

async fn delivered(state: &AppState, channel: i64, items: &[Item]) -> Result<(), sqlx::Error> {
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    sqlx::query(
        "INSERT INTO deliveries (channel_id, release_group_id) \
         SELECT $1, unnest($2::text[]) ON CONFLICT DO NOTHING",
    )
    .bind(channel)
    .bind(ids)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "UPDATE notification_channels SET last_sent_at = now(), failures = 0, last_error = NULL \
         WHERE id = $1",
    )
    .bind(channel)
    .execute(&state.db)
    .await?;
    Ok(())
}

async fn send_pending(state: &AppState, channel: &Channel) -> anyhow::Result<Result<(), String>> {
    let items: Vec<Item> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ITEMS} WHERE n.user_id = $1 AND n.found_at >= $2 AND NOT EXISTS \
           (SELECT 1 FROM deliveries d WHERE d.channel_id = $3 AND d.release_group_id = g.id) \
         ORDER BY n.found_at, g.id"
    )))
    .bind(channel.user_id)
    .bind(channel.created_at)
    .bind(channel.id)
    .fetch_all(&state.db)
    .await?;
    if items.is_empty() {
        return Ok(Ok(()));
    }
    let open = |sealed: &[u8]| state.secret.open(sealed);
    let Some(url) = open(&channel.url) else {
        return Ok(Err("Enter this address again: its key was lost.".into()));
    };
    let target = Target {
        kind: channel.kind.clone(),
        url,
        token: channel.token.as_deref().and_then(open),
        link_base: channel.link_base.clone(),
    };
    let base = &target.link_base;
    // A webhook is read by a program, which would rather have everything in one request.
    if items.len() <= SINGLY && target.kind != "webhook" {
        for item in &items {
            let click = format!("{base}/releases/{}", item.id);
            let message = format!("{}\n{}", line(item), detail(item));
            let one = std::slice::from_ref(item);
            if let Err(e) = publish(&target, "New release", &message, &click, one).await {
                return Ok(Err(e));
            }
            delivered(state, channel.id, one).await?;
        }
    } else {
        let title = match items.len() {
            1 => "New release".to_string(),
            n => format!("{n} new releases"),
        };
        let click = format!("{base}/new");
        if let Err(e) = publish(&target, &title, &summary(&items), &click, &items).await {
            return Ok(Err(e));
        }
        delivered(state, channel.id, &items).await?;
    }
    Ok(Ok(()))
}

/// One round: note what is new, then send whatever each channel has not had.
pub async fn run_once(state: &AppState) -> anyhow::Result<()> {
    collect(state).await?;
    let channels: Vec<Channel> = sqlx::query_as(
        "SELECT id, user_id, kind, url, token, link_base, created_at, failures \
         FROM notification_channels WHERE next_attempt <= now() ORDER BY id",
    )
    .fetch_all(&state.db)
    .await?;
    for channel in channels {
        if let Err(why) = send_pending(state, &channel).await? {
            let delay = (60_i32 << channel.failures.min(6)).min(3600);
            sqlx::query(
                "UPDATE notification_channels SET failures = failures + 1, last_error = $2, \
                   next_attempt = now() + make_interval(secs => $3) WHERE id = $1",
            )
            .bind(channel.id)
            .bind(why)
            .bind(f64::from(delay))
            .execute(&state.db)
            .await?;
        }
    }
    Ok(())
}

pub async fn worker(state: AppState) {
    loop {
        if let Err(e) = run_once(&state).await {
            tracing::error!("notifications: {e:#}");
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// Escapes text for XML, dropping the characters XML cannot hold at all.
fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn rss(base: &str, items: &[Item]) -> String {
    let base = xml(base);
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel>\
         <title>Engramstack new releases</title><link>{base}/new</link>\
         <description>Releases from artists you follow</description>"
    );
    for item in items {
        let id = xml(&item.id);
        out.push_str(&format!(
            "<item><title>{}</title><link>{base}/releases/{id}</link>\
             <guid isPermaLink=\"false\">{id}</guid><pubDate>{}</pubDate>\
             <description>{}</description></item>",
            xml(&line(item)),
            item.found_at.to_rfc2822(),
            xml(&detail(item)),
        ));
    }
    out.push_str("</channel></rss>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntfy_addresses_split_into_server_and_topic() {
        let split = |s: &str| {
            let (server, topic) = ntfy_topic(&address(s).unwrap()).unwrap();
            (server.to_string(), topic)
        };
        assert_eq!(
            split("https://ntfy.sh/mytopic"),
            ("https://ntfy.sh/".into(), "mytopic".into())
        );
        assert_eq!(
            split("http://box:8080/ntfy/music/"),
            ("http://box:8080/ntfy".into(), "music".into())
        );
        assert!(ntfy_topic(&address("https://ntfy.sh").unwrap()).is_none());
        assert!(address("file:///etc/passwd").is_err());
        assert!(address("https://a:b@host/x").is_err());
    }

    #[test]
    fn feed_text_cannot_break_out_of_the_xml() {
        let item = Item {
            id: "x".into(),
            title: "<script> & \u{0}\u{b}".into(),
            artist: "A \"B\"".into(),
            date: None,
            kind: None,
            found_at: Utc::now(),
        };
        let feed = rss("http://here", &[item]);
        assert!(feed.contains("<title>A &quot;B&quot;: &lt;script&gt; &amp; </title>"));
    }
}
