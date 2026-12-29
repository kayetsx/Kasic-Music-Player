//! YouTube Music, signed in when [account] is: pages, search, song radio and the audio itself. Ported from the Android app's InnerTube.kt.
use crate::{account, player::Sound, stream::Pieces};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::{LazyLock, Mutex}, thread, time::Duration};

const ORIGIN: &str = "https://music.youtube.com";
const WEB_VERSION: &str = "1.20260707.12.00";
const FIREFOX: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
const VISION: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const MAX_AUDIO: u64 = 300 << 20;

pub type Res<T> = Result<T, String>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song { pub id: String, pub title: String, pub artist: String, pub thumb: Option<String> }

#[derive(Clone, Debug, PartialEq)]
pub enum Place { Browse(String, Option<String>), /** what for, and which of [FILTERS] */ Search(String, usize), Library, Downloads }

/// A search for one kind of thing, as YouTube Music's own chips send it.
const FILTERS: [(&str, Option<&str>); 5] = [("All", None), ("Songs", Some("EgWKAQIIAWoMEA4QChADEAQQCRAF")), ("Artists", Some("EgWKAQIgAWoMEA4QChADEAQQCRAF")), ("Albums", Some("EgWKAQIYAWoMEA4QChADEAQQCRAF")), ("Playlists", Some("EgWKAQIoAWoMEA4QChADEAQQCRAF"))];

/// Something on a page: a song (video_id, no browse) or a place to open (album, playlist, artist).
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub title: String, pub subtitle: String, pub thumb: Option<String>, pub video_id: Option<String>,
    pub browse: Option<(String, Option<String>)>, pub round: bool,
    /// as linked in the subtitle; None when nothing there links to an artist
    pub artist: Option<String>,
    pub explicit: bool,
}

impl Item {
    pub fn song(&self) -> Option<Song> {
        if self.browse.is_some() { return None }
        const TYPES: [&str; 7] = ["Song", "Video", "Album", "Single", "EP", "Playlist", "Artist"];
        let artist = self.artist.clone().unwrap_or_else(|| self.subtitle.split(" • ").find(|p| !TYPES.contains(p)).unwrap_or("").into());
        Some(Song { id: self.video_id.clone()?, title: self.title.clone(), artist, thumb: self.thumb.clone() })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// a row of covers, a page at a time
    Cards,
    /// covers, all of them
    Grid,
    /// a carousel of songs
    Mix,
    /// an album's, playlist's or search's songs
    List,
}
#[derive(Clone, Debug)]
pub struct Shelf { pub title: String, pub items: Vec<Item>, pub kind: Kind, /** YouTube's own page for all of it */ pub more: Option<(String, Option<String>)> }
/// Where a page goes on: YouTube sends long ones a part at a time. `visitor` is who it sent the first part to; without it Home ends early.
#[derive(Clone, Debug, PartialEq)]
pub struct Next { endpoint: &'static str, token: String, visitor: Option<String> }
#[derive(Clone, Debug, Default)]
pub struct Page { pub title: String, pub subtitle: String, pub byline: String, pub thumb: Option<String>, pub shelves: Vec<Shelf>, pub chips: Vec<Chip>, pub next: Option<Next> }
/// A mood on Home ("Relax", "Focus"...): the same page, for that mood.
#[derive(Clone, Debug)]
pub struct Chip { pub name: String, pub place: Place, pub on: bool }

// --- network ---

pub static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build().into()
});

pub const OFFLINE: &str = "Can't reach YouTube Music. Check your internet connection.";

pub const BOT_CHECK: &str = "YouTube asks for a bot check. Trying again later usually works.";
/// Trouble that every song has now, and that goes away.
pub fn passing(e: &str) -> bool { e == OFFLINE || e == BOT_CHECK }

/// What went wrong, in words for the listener.
fn plain(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(429) => BOT_CHECK.into(),
        ureq::Error::StatusCode(c) => format!("YouTube Music answered {c}."),
        _ => OFFLINE.into(),
    }
}

fn post(endpoint: &str, mut body: Value) -> Res<Value> {
    // what a continuation brought along stays
    body["context"]["client"]["clientName"] = json!("WEB_REMIX");
    body["context"]["client"]["clientVersion"] = json!(WEB_VERSION);
    body["context"]["client"]["hl"] = json!("en");
    let auth = account::headers(ORIGIN);
    let mut request = HTTP.post(format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"))
        .header("User-Agent", FIREFOX).header("Origin", ORIGIN).header("Referer", "https://music.youtube.com/")
        .header("X-YouTube-Client-Name", "67").header("X-YouTube-Client-Version", WEB_VERSION);
    for (k, v) in &auth { request = request.header(*k, v) }
    let sent = auth.first().map(|(_, cookies)| cookies);
    let mut reply = request.send_json(body).map_err(|e| {
        if let (ureq::Error::StatusCode(401), Some(sent)) = (&e, sent) { account::refused(sent) }
        plain(e)
    })?;
    if let Some(sent) = sent {
        account::absorb(sent, &reply.headers().get_all("set-cookie").iter().filter_map(|v| Some(v.to_str().ok()?.to_string())).collect::<Vec<_>>());
    }
    let json = reply.body_mut().with_config().limit(32 << 20).read_json().map_err(plain)?;
    if let Some(sent) = sent.filter(|_| to_guest(&json)) { account::refused(sent) }
    Ok(json)
}

/// Whether YouTube took the request for a guest's. A sign-in it no longer accepts gets this, not an error.
fn to_guest(json: &Value) -> bool {
    json["responseContext"]["serviceTrackingParams"].as_array().into_iter().flatten().filter_map(|s| s["params"].as_array()).flatten()
        .any(|p| p["key"] == "logged_in" && p["value"] == "0")
}

pub fn open(place: &Place) -> Res<Page> {
    match place {
        Place::Library if !account::signed_in() => Ok(Page::default()),
        Place::Library => open(&Place::Browse("FEmusic_liked_playlists".into(), None)),
        Place::Downloads => Ok(Page::default()), // App fills it in
        Place::Search(q, filter) => {
            let mut body = json!({"query": q});
            if let Some(p) = FILTERS[*filter].1 { body["params"] = json!(p) }
            let reply = post("search", body)?;
            let mut page = parse_search(&reply);
            page.chips = FILTERS.iter().enumerate().map(|(i, f)| Chip { name: f.0.into(), place: Place::Search(q.clone(), i), on: i == *filter }).collect();
            // only a filtered search goes on
            if *filter > 0 { page.next = next("search", &reply, continuation(find(&reply, "musicShelfRenderer"))) }
            Ok(page)
        }
        Place::Browse(id, params) => {
            let mut body = json!({"browseId": id});
            if let Some(p) = params { body["params"] = json!(p) }
            let reply = post("browse", body)?;
            let mut page = parse_page(&reply);
            if id.starts_with("VL") { load_rest(&reply, &mut page) }
            // Home goes on with more shelves, the library's grid with more covers
            if id.starts_with("FEmusic_") {
                let token = continuation(find(&reply, "sectionListRenderer").map(|s| &s["continuations"])).or_else(|| continuation(find(&reply, "gridRenderer")));
                page.next = next("browse", &reply, token);
            }
            // an album's tracks carry no art or artist of their own
            if id.starts_with("MPRE") {
                for it in page.shelves.iter_mut().filter(|s| s.kind == Kind::List).flat_map(|s| &mut s.items) {
                    if it.thumb.is_none() { it.thumb = page.thumb.clone() }
                    if it.subtitle.trim().is_empty() { it.subtitle = page.byline.clone() }
                }
            }
            Ok(page)
        }
    }
}

fn next(endpoint: &'static str, reply: &Value, token: Option<String>) -> Option<Next> {
    Some(Next { endpoint, token: token?, visitor: string(&reply["responseContext"]["visitorData"]) })
}

/// The next part of a page, for [Page::add].
pub fn more(next: &Next) -> Res<Page> {
    let mut body = json!({"continuation": next.token});
    if let Some(v) = &next.visitor { body["context"]["client"]["visitorData"] = json!(v) }
    Ok(parse_part(&post(next.endpoint, body)?, next))
}

fn parse_part(reply: &Value, before: &Next) -> Page {
    let mut shelves = parse_page(reply).shelves;
    if shelves.is_empty() {
        // a part of a list or grid is its items alone
        let items = parse_items(reply);
        // a part with nothing in it is the end, whatever it says
        if items.is_empty() { return Page::default() }
        shelves.push(Shelf { title: String::new(), items, kind: Kind::List, more: None });
    }
    Page { shelves, next: continuation(Some(reply)).map(|token| Next { token, ..before.clone() }), ..Default::default() }
}

/// A playlist sends about 100 songs at a time: fetch the rest, up to 1,000.
fn load_rest(first: &Value, page: &mut Page) {
    let Some(list) = page.shelves.iter_mut().find(|s| s.kind == Kind::List) else { return };
    let mut token = first_more(first);
    for _ in 0..10 {
        let Some(t) = token else { break };
        let Ok(next) = post("browse", json!({"continuation": t})) else { break };
        list.items.extend(collect(&next, &["musicResponsiveListItemRenderer"]).into_iter().filter_map(|(k, v)| parse_item(k, v)).filter(|i| i.song().is_some()));
        token = continuation(Some(&next));
    }
}

/// The signed-in account's name.
pub fn name() -> Option<String> {
    let menu = post("account/account_menu", json!({})).ok()?;
    Some(text(&find(&menu, "activeAccountHeaderRenderer")?["accountName"])).filter(|n| !n.is_empty())
}

/// Whether the account likes a song; None when YouTube doesn't say.
pub fn liked(id: &str) -> Option<bool> {
    let next = post("next", json!({"videoId": id, "isAudioOnly": true})).ok()?;
    Some(find(&next, "likeButtonRenderer")?["likeStatus"].as_str()? == "LIKE")
}

pub fn like(id: &str, on: bool) -> Res<()> { post(if on { "like/like" } else { "like/removelike" }, json!({"target": {"videoId": id}})).map(|_| ()) }

/// Songs like this one, as YouTube Music's Up next builds it.
pub fn radio(id: &str) -> Res<Vec<Song>> {
    let reply = post("next", json!({"videoId": id, "playlistId": format!("RDAMVM{id}"), "isAudioOnly": true}))?;
    Ok(collect(&reply, &["playlistPanelVideoRenderer"]).into_iter().filter_map(|(_, o)| {
        let id = o["videoId"].as_str()?.to_string();
        let artist = Some(text(&o["shortBylineText"])).filter(|t| !t.is_empty())
            .unwrap_or_else(|| text(&o["longBylineText"]).split(" • ").next().unwrap_or("").into());
        let thumb = last_url(&o["thumbnail"]["thumbnails"]).unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"));
        Some(Song { title: text(&o["title"]), artist, thumb: Some(thumb), id })
    }).collect())
}

/// YouTube Music's own lyrics for a song: words only.
pub fn lyrics(id: &str) -> Option<String> {
    let next = post("next", json!({"videoId": id, "isAudioOnly": true})).ok()?;
    let tab = collect_str(&next, "browseId").into_iter().find(|b| b.starts_with("MPLYt"))?.to_string();
    let page = post("browse", json!({"browseId": tab})).ok()?;
    Some(text(&find(&page, "musicDescriptionShelfRenderer")?["description"])).filter(|t| !t.trim().is_empty())
}

/// YouTube wants a visitor id with every song request; one lasts the whole run.
pub fn visitor(fresh: bool) -> Res<String> {
    static ID: Mutex<Option<String>> = Mutex::new(None);
    let mut id = ID.lock().unwrap();
    if let (Some(v), false) = (&*id, fresh) { return Ok(v.clone()) }
    let html = HTTP.get("https://music.youtube.com/").header("User-Agent", FIREFOX).header("Accept-Language", "en")
        .call().map_err(plain)?.body_mut().read_to_string().map_err(plain)?;
    let v = html.split_once("\"VISITOR_DATA\":\"").and_then(|(_, r)| r.split_once('"')).ok_or("YouTube Music sent an unexpected page.")?.0.to_string();
    *id = Some(v.clone());
    Ok(v)
}

/// Songs longer than this play while they load.
const LONG: Duration = Duration::from_secs(15 * 60);

/// A song to play now, and its length.
pub fn sound(id: &str) -> Res<(Sound, Duration)> {
    // a visitor id can go stale: one more try with a new one
    let ask = |fresh| visitor(fresh).and_then(|v| links(id, &v));
    let found = ask(false).or_else(|_| ask(true))?;
    if found.2 > LONG && let Some(master) = &found.1 && let Ok(list) = hls(master) {
        return Ok((Sound::Long(std::sync::Arc::new(Pieces::new(list))), found.2));
    }
    whole(found).or_else(|_| whole(ask(true)?)).map(|(data, length)| (Sound::Whole(data.into()), length))
}

/// A whole song (AAC) and its length.
pub fn audio(id: &str) -> Res<(Vec<u8>, Duration)> {
    // a visitor id can go stale: one more try with a new one
    let ask = |fresh| visitor(fresh).and_then(|v| links(id, &v)).and_then(whole);
    ask(false).or_else(|_| ask(true))
}

type Links = (Option<String>, Option<String>, Duration);

fn whole((file, hls, length): Links) -> Res<(Vec<u8>, Duration)> {
    // YouTube refuses some visitors everything after a file's first 1 MiB, but still sends them the same song in HLS pieces
    let data = file.ok_or(String::new()).and_then(|u| fetch(&u)).or_else(|e| match hls { Some(u) => pieces(&u), None if e.is_empty() => Err("YouTube sent no audio Kasic can play for this song.".into()), None => Err(e) })?;
    Ok((data, length))
}

/// Where a song's audio is: the MP4 file, the HLS list, and how long it plays.
pub fn links(id: &str, visitor: &str) -> Res<Links> {
    let reply: Value = HTTP.post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", VISION).header("Origin", "https://www.youtube.com")
        .header("X-YouTube-Client-Name", "101").header("X-YouTube-Client-Version", "1.02").header("X-Goog-Visitor-Id", visitor)
        .send_json(json!({"videoId": id, "contentCheckOk": true, "racyCheckOk": true, "context": {"client": {
            "clientName": "VISIONOS", "clientVersion": "1.02", "deviceMake": "Apple", "deviceModel": "RealityDevice17,1", "userAgent": VISION,
            "osName": "visionOS", "osVersion": "26.5.23O471", "hl": "en", "visitorData": visitor}}})).map_err(plain)?
        .body_mut().with_config().limit(32 << 20).read_json().map_err(plain)?;
    let status = &reply["playabilityStatus"];
    if status["status"] != "OK" { return Err(friendly(status["reason"].as_str().unwrap_or("This song can't be played."))) }
    let file = reply["streamingData"]["adaptiveFormats"].as_array().into_iter().flatten().find(|f| f["itag"] == 140).and_then(|f| string(&f["url"]));
    let secs = string(&reply["videoDetails"]["lengthSeconds"]).and_then(|s| s.parse().ok()).unwrap_or(0);
    Ok((file, string(&reply["streamingData"]["hlsManifestUrl"]), Duration::from_secs(secs)))
}

fn fetch(url: &str) -> Res<Vec<u8>> {
    // without a Range header YouTube sends at listening speed
    HTTP.get(url).header("User-Agent", VISION).header("Range", "bytes=0-").config().timeout_global(Some(Duration::from_secs(120))).build()
        .call().map_err(plain)?.body_mut().with_config().limit(MAX_AUDIO).read_to_vec()
        .map_err(|e| if matches!(e, ureq::Error::BodyExceedsLimit(_)) { "This one is too long for Kasic to load.".into() } else { plain(e) })
}

/// The pieces of an HLS list: how long each is, and where.
pub fn hls(master: &str) -> Res<Vec<(Duration, String)>> {
    let list = |url: &str| HTTP.get(url).header("User-Agent", VISION).call().and_then(|mut r| r.body_mut().read_to_string()).map_err(plain);
    let master = list(master)?;
    // 234 is the 128 kbit/s sound
    let audio = master.lines().find(|l| l.contains("TYPE=AUDIO") && l.contains("GROUP-ID=\"234\"")).and_then(|l| l.split("URI=\"").nth(1)?.split('"').next()).ok_or("YouTube sent no audio Kasic can play for this song.")?;
    let list = list(audio)?;
    let mut long = Duration::ZERO;
    let mut all = vec![];
    for l in list.lines() {
        if let Some(s) = l.strip_prefix("#EXTINF:") { long = s.split(',').next().and_then(|s| Duration::try_from_secs_f64(s.parse().ok()?).ok()).unwrap_or_default() }
        else if l.starts_with("https://") { all.push((long, l.into())) }
    }
    Ok(all)
}

pub fn piece(url: &str) -> Res<Vec<u8>> { fetch(url).map(|p| without_tag(&p).to_vec()) }

/// A whole song from its pieces.
pub fn pieces(master: &str) -> Res<Vec<u8>> {
    let urls = hls(master)?;
    let mut song = vec![];
    for four in urls.chunks(4) {
        let parts: Vec<Res<Vec<u8>>> = thread::scope(|s| four.iter().map(|(_, u)| s.spawn(|| piece(u))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap_or_else(|_| Err("A piece of the song was lost.".into()))).collect());
        for p in parts { song.extend_from_slice(&p?) }
        if song.len() as u64 > MAX_AUDIO { return Err("This one is too long for Kasic to load.".into()) }
    }
    if song.is_empty() { Err("YouTube sent no audio Kasic can play for this song.".into()) } else { Ok(song) }
}

/// Each piece starts with an ID3 tag; its size is written 7 bits to a byte.
fn without_tag(piece: &[u8]) -> &[u8] {
    if piece.len() < 10 || !piece.starts_with(b"ID3") { return piece }
    let size = piece[6..10].iter().fold(0, |n, b| n << 7 | (*b & 0x7f) as usize);
    piece.get(10 + size..).unwrap_or(&[])
}

/// YouTube's reasons in plain words.
fn friendly(reason: &str) -> String {
    let r = reason.to_lowercase();
    if r.contains("age") && (r.contains("confirm") || r.contains("restricted")) { "This song is age-restricted on YouTube.".into() }
    else if r.contains("bot") { BOT_CHECK.into() }
    else { reason.into() }
}

// --- parsing: YouTube Music nests renderers deeply and moves them around, so search for them by name ---

fn parse_search(reply: &Value) -> Page {
    // one result per section, each labelled "Song", "Artist", "Album"...: group them by that label
    let mut groups: Vec<(String, Vec<Item>)> = vec![];
    for section in find(reply, "sectionListRenderer").and_then(|s| s["contents"].as_array()).into_iter().flatten() {
        for (k, v) in collect(&section["itemSectionRenderer"], &["musicResponsiveListItemRenderer"]) {
            let Some(mut it) = parse_item(k, v) else { continue };
            let sub = it.subtitle.clone();
            let (label, rest) = sub.split_once(" • ").unwrap_or((&sub, &sub));
            it.subtitle = rest.into();
            match groups.iter_mut().find(|g| g.0 == label) { Some(g) => g.1.push(it), None => groups.push((label.into(), vec![it])) }
        }
    }
    groups.sort_by_key(|(_, items)| if items[0].round { 0 } else if items[0].video_id.is_some() { 1 } else { 2 });
    let mut page = parse_page(reply);
    let grouped = groups.into_iter().map(|(title, items)| Shelf { title, kind: if items[0].video_id.is_some() { Kind::List } else { Kind::Cards }, items, more: None });
    page.shelves = grouped.chain(page.shelves).collect();
    if let Some(top) = find(reply, "musicCardShelfRenderer").and_then(top_result) {
        page.shelves.insert(0, Shelf { title: "Top result".into(), items: vec![top], kind: Kind::List, more: None });
    }
    page
}

fn top_result(card: &Value) -> Option<Item> {
    let nav = find(&card["title"], "navigationEndpoint")?;
    let browse = find(nav, "browseEndpoint").and_then(target);
    let video_id = find(nav, "watchEndpoint").and_then(|w| string(&w["videoId"]));
    if browse.is_none() && video_id.is_none() { return None }
    let mut subtitle = text(&card["subtitle"]);
    // a song's subtitle starts with its type: drop it, the artist comes next
    if browse.is_none() && let Some((_, rest)) = subtitle.split_once(" • ") { subtitle = rest.into() }
    Some(Item {
        title: text(&card["title"]), subtitle, thumb: art_in(&card["thumbnail"]), video_id, artist: artist_of(&card["subtitle"]),
        round: browse.as_ref().is_some_and(|b| b.0.starts_with("UC")), browse, explicit: explicit(card),
    })
}

/// Marked E. The badges are the item's own: its buttons and menu have icons too.
fn explicit(o: &Value) -> bool { ["badges", "subtitleBadges"].iter().any(|k| collect_str(&o[*k], "iconType").contains(&"MUSIC_EXPLICIT_BADGE")) }

impl Page {
    /// Goes on with the part that came after.
    pub fn add(&mut self, part: Page) {
        for s in part.shelves {
            match self.shelves.last_mut() { Some(last) if s.title.is_empty() => last.items.extend(s.items), _ => self.shelves.push(s) }
        }
        self.next = part.next;
    }

    /// Without the songs marked E. Albums and playlists stay: they may hold others.
    pub fn clean(mut self) -> Self {
        for s in &mut self.shelves { s.items.retain(|i| !i.explicit || i.browse.is_some()) }
        self.shelves.retain(|s| !s.items.is_empty());
        self
    }
}

fn parse_items(v: &Value) -> Vec<Item> {
    collect(v, &["musicResponsiveListItemRenderer", "musicTwoRowItemRenderer", "musicNavigationButtonRenderer"]).into_iter().filter_map(|(k, v)| parse_item(k, v)).collect()
}

fn parse_page(reply: &Value) -> Page {
    let shelves = collect(reply, &["musicCarouselShelfRenderer", "musicShelfRenderer", "musicPlaylistShelfRenderer", "gridRenderer"]).into_iter().filter_map(|(key, shelf)| {
        let items = parse_items(shelf);
        if items.is_empty() { return None }
        let title = match key {
            "musicCarouselShelfRenderer" => find(&shelf["header"], "title").map(text).unwrap_or_default(),
            "gridRenderer" => text(&shelf["header"]["gridHeaderRenderer"]["title"]),
            _ => text(&shelf["title"]),
        };
        let kind = match key {
            "musicCarouselShelfRenderer" if items.iter().all(|i| i.song().is_some()) => Kind::Mix,
            "musicCarouselShelfRenderer" => Kind::Cards,
            "gridRenderer" => Kind::Grid,
            _ => Kind::List,
        };
        let more = find(&shelf["header"], "browseEndpoint").and_then(target);
        Some(Shelf { title, items, kind, more })
    }).collect();
    let chips = collect(reply, &["chipCloudChipRenderer"]).into_iter().filter_map(|(_, c)| {
        let on = c["isSelected"] == true;
        let (id, params) = target(&c[if on { "onDeselectedCommand" } else { "navigationEndpoint" }]["browseEndpoint"])?;
        Some(Chip { name: text(&c["text"]), place: Place::Browse(id, params), on })
    }).collect();
    let header = find_where(reply, &|k| k.starts_with("music") && k.ends_with("HeaderRenderer") && k != "musicCarouselShelfBasicHeaderRenderer");
    let Some(h) = header else { return Page { shelves, chips, ..Default::default() } };
    let subtitle = ["straplineTextOne", "subtitle", "secondSubtitle"].map(|k| text(&h[k])).into_iter().filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join(" • ");
    Page { title: text(&h["title"]), subtitle, byline: text(&h["straplineTextOne"]), thumb: art_in(h), shelves, chips, next: None }
}

fn parse_item(key: &str, o: &Value) -> Option<Item> {
    let nav = &o["navigationEndpoint"];
    let browse = target(&nav["browseEndpoint"]);
    let round = find(&nav["browseEndpoint"], "pageType").is_some_and(|t| t == "MUSIC_PAGE_TYPE_ARTIST");
    let thumb = art_in(&o["thumbnail"]).or_else(|| art_in(&o["thumbnailRenderer"]));
    let mut item = match key {
        "musicNavigationButtonRenderer" => Item { title: text(&o["buttonText"]), browse: target(&o["clickCommand"]["browseEndpoint"]), ..Default::default() },
        "musicResponsiveListItemRenderer" => {
            let cols: Vec<&Value> = o["flexColumns"].as_array()?.iter().map(|c| &c["musicResponsiveListItemFlexColumnRenderer"]["text"]).collect();
            let texts: Vec<String> = cols.iter().map(|c| text(c)).collect();
            // an album's tracks leave the artist column empty and put the play count after it: drop that
            let subtitle = if texts.len() > 2 && texts[1].trim().is_empty() { String::new() }
                else { texts.iter().skip(1).filter(|t| !t.trim().is_empty()).cloned().collect::<Vec<_>>().join(" • ") };
            Item {
                title: texts.first()?.clone(), subtitle, thumb, browse, round,
                video_id: string(&o["playlistItemData"]["videoId"]).or_else(|| string(&find(&o["flexColumns"], "watchEndpoint")?["videoId"])),
                artist: cols.iter().skip(1).find_map(|c| artist_of(c)), ..Default::default()
            }
        }
        _ => Item {
            title: text(&o["title"]), subtitle: text(&o["subtitle"]), thumb, round, video_id: string(&nav["watchEndpoint"]["videoId"]),
            browse: browse.or_else(|| Some((format!("VL{}", string(&nav["watchPlaylistEndpoint"]["playlistId"])?), None))), artist: artist_of(&o["subtitle"]), ..Default::default()
        },
    };
    item.explicit = explicit(o);
    (!item.title.trim().is_empty() && (item.video_id.is_some() || item.browse.is_some())).then_some(item)
}

/// The token for a playlist's next songs. Only from its own shelf: another one on the page brings songs YouTube suggests adding.
fn first_more(reply: &Value) -> Option<String> { continuation(find(reply, "musicPlaylistShelfRenderer")) }

fn continuation(v: Option<&Value>) -> Option<String> {
    find(v?, "continuationCommand").and_then(|c| string(&c["token"])).or_else(|| string(&find(v?, "nextContinuationData")?["continuation"]))
}

fn target(b: &Value) -> Option<(String, Option<String>)> { Some((string(&b["browseId"])?, string(&b["params"]))) }
fn string(v: &Value) -> Option<String> { v.as_str().filter(|s| !s.is_empty()).map(Into::into) }
fn art_in(v: &Value) -> Option<String> { last_url(find(v, "thumbnails")?) }
fn last_url(v: &Value) -> Option<String> { string(&v.as_array()?.last()?["url"]) }

fn text(o: &Value) -> String {
    match o["runs"].as_array() {
        Some(runs) => runs.iter().filter_map(|r| r["text"].as_str()).collect(),
        None => o["simpleText"].as_str().unwrap_or("").into(),
    }
}

/// The part of a "Song • Artist • Album" text that links to an artist (or a channel).
fn artist_of(o: &Value) -> Option<String> {
    let (mut part, mut linked) = (String::new(), false);
    for run in o["runs"].as_array()? {
        let t = run["text"].as_str().unwrap_or("");
        if t.trim() == "•" { if linked { return Some(part) } part.clear(); continue }
        part += t;
        linked |= run["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().is_some_and(|b| b.starts_with("UC"));
    }
    linked.then_some(part)
}

/// Art at the size it's shown: YouTube Music's image links carry their size.
pub fn sized(url: &str, px: u32) -> String {
    match url.rfind("=w") { Some(i) => format!("{}=w{px}-h{px}-l90-rj", &url[..i]), None => url.into() }
}

/// Every object under one of `keys`, not looking inside the ones found.
fn collect<'a>(v: &'a Value, keys: &[&str]) -> Vec<(&'a str, &'a Value)> {
    fn walk<'a>(v: &'a Value, keys: &[&str], out: &mut Vec<(&'a str, &'a Value)>) {
        match v {
            Value::Object(m) => for (k, v) in m { if keys.contains(&k.as_str()) && v.is_object() { out.push((k, v)) } else { walk(v, keys, out) } },
            Value::Array(a) => for v in a { walk(v, keys, out) },
            _ => {}
        }
    }
    let mut out = vec![];
    walk(v, keys, &mut out);
    out
}

fn collect_str<'a>(v: &'a Value, key: &str) -> Vec<&'a str> {
    match v {
        Value::Object(m) => m.iter().flat_map(|(k, v)| match v { Value::String(s) if k == key => vec![s.as_str()], _ => collect_str(v, key) }).collect(),
        Value::Array(a) => a.iter().flat_map(|v| collect_str(v, key)).collect(),
        _ => vec![],
    }
}

fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> { find_where(v, &|k| k == key) }

fn find_where<'a>(v: &'a Value, hit: &dyn Fn(&str) -> bool) -> Option<&'a Value> {
    match v {
        Value::Object(m) => m.iter().find(|(k, _)| hit(k)).map(|(_, v)| v).or_else(|| m.values().find_map(|v| find_where(v, hit))),
        Value::Array(a) => a.iter().find_map(|v| find_where(v, hit)),
        _ => None,
    }
}

/// `more` without the songs already in `queue`, or twice in itself.
pub fn new_songs(queue: &[Song], more: Vec<Song>) -> Vec<Song> {
    let mut seen: HashSet<String> = queue.iter().map(|s| s.id.clone()).collect();
    more.into_iter().filter(|s| seen.insert(s.id.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    // the Android app's saved replies from YouTube Music
    fn reply(s: &str) -> Value { serde_json::from_str(s).unwrap() }
    fn songs(p: &Page) -> Vec<Song> { p.shelves.iter().find(|s| s.kind == Kind::List).unwrap().items.iter().filter_map(Item::song).collect() }

    #[test] fn an_ended_sign_in_is_answered_as_a_guest() {
        let answer = |v: &str| json!({"responseContext": {"serviceTrackingParams": [{"service": "CSI"}, {"service": "GFEEDBACK", "params": [{"key": "x", "value": "0"}, {"key": "logged_in", "value": v}]}]}});
        assert!(to_guest(&answer("0")) && !to_guest(&answer("1")) && !to_guest(&json!({})));
    }
    #[test] fn album() {
        let page = parse_page(&reply(include_str!("../../app/src/test/resources/album.json")));
        assert!(page.title.starts_with("Abbey Road"));
        assert_eq!(page.byline, "The Beatles");
        let s = songs(&page);
        assert_eq!((s.len(), s[0].title.as_str(), s[0].id.as_str()), (3, "Come Together (2019 Mix)", "45cYwDMibGo"));
        assert_eq!(page.shelves[0].items[0].subtitle, ""); // not the play count
    }

    #[test] fn playlist() {
        let mut json = reply(include_str!("../../app/src/test/resources/playlist.json"));
        let artists: Vec<String> = songs(&parse_page(&json)).into_iter().map(|s| s.artist).collect();
        assert_eq!(artists, ["Queen", "The White Stripes", "Nirvana"]);
        let list = &mut json["contents"]["twoColumnBrowseResultsRenderer"]["secondaryContents"]["sectionListRenderer"];
        let other = list["continuations"][0]["nextContinuationData"]["continuation"].as_str().unwrap().to_string();
        list["contents"][0]["musicPlaylistShelfRenderer"]["contents"].as_array_mut().unwrap().remove(3);
        assert_eq!(first_more(&json), None); // a short playlist has no more
        let whole = reply(include_str!("../../app/src/test/resources/playlist.json"));
        assert!(first_more(&whole).is_some_and(|t| t != other)); // not the token that brings suggestions
    }

    #[test] fn search() {
        let page = parse_search(&reply(include_str!("../../app/src/test/resources/search.json")));
        assert_eq!(page.shelves[0].title, "Top result");
        assert_eq!(page.shelves[0].items[0].song().unwrap().artist, "Shakira");
        let s = page.shelves.iter().find(|s| s.title == "Canción").unwrap().items[0].song().unwrap();
        assert_eq!((s.id.as_str(), s.artist.as_str()), ("nOj6d-HOw2w", "Shakira"));
        assert!(page.shelves.iter().flat_map(|s| &s.items).any(|i| i.round && i.title == "Shakira"));
    }

    #[test] fn explicit_songs_can_go() {
        let badge = json!([{"musicInlineBadgeRenderer": {"icon": {"iconType": "MUSIC_EXPLICIT_BADGE"}}}]);
        let song = |id: &str, badges: Value| parse_item("musicResponsiveListItemRenderer", &json!({"badges": badges, "playlistItemData": {"videoId": id},
            "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": id}]}}}]})).unwrap();
        let shelf = |items| Shelf { title: String::new(), items, kind: Kind::List, more: None };
        let page = Page { shelves: vec![shelf(vec![song("a", badge.clone()), song("b", Value::Null)]), shelf(vec![song("c", badge)])], ..Default::default() }.clean();
        assert_eq!(page.shelves.len(), 1);
        assert_eq!(songs(&page)[0].id, "b");
    }

    #[test] fn pages_go_on_until_an_empty_part() {
        let song = |id: &str| json!({"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": id}, "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": id}]}}}]}});
        let token = json!([{"nextContinuationData": {"continuation": "t2"}}]);
        let first = Next { endpoint: "search", token: "t1".into(), visitor: Some("v".into()) };
        let mut page = Page { shelves: vec![Shelf { title: "Songs".into(), items: parse_items(&song("a")), kind: Kind::List, more: None }], next: Some(first.clone()), ..Default::default() };
        page.add(parse_part(&json!({"musicShelfContinuation": {"contents": [song("b")], "continuations": token}}), &first));
        assert_eq!(songs(&page).iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(page.next, Some(Next { token: "t2".into(), ..first.clone() }));
        page.add(parse_part(&json!({"sectionListContinuation": {"contents": [{"musicShelfRenderer": {"title": {"runs": [{"text": "New"}]}, "contents": [song("c")]}}], "continuations": token}}), &first));
        assert_eq!(page.shelves.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Songs", "New"]);
        page.add(parse_part(&json!({"musicShelfContinuation": {"continuations": token}}), &first));
        assert_eq!((page.shelves.len(), page.next), (2, None));
    }

    /// Talks to YouTube Music.
    #[test] #[ignore] fn feeds_and_searches_go_on() {
        for place in [Place::Browse(crate::HOME.into(), None), Place::Search("coldplay".into(), 1), Place::Search("coldplay".into(), 3)] {
            let mut page = open(&place).unwrap();
            let count = |p: &Page| p.shelves.iter().map(|s| s.items.len()).sum::<usize>();
            let (shelves, items) = (page.shelves.len(), count(&page));
            for _ in 0..3 { if let Some(n) = page.next.clone() { page.add(more(&n).unwrap()) } }
            println!("{place:?}: {shelves} -> {} shelves, {items} -> {} items", page.shelves.len(), count(&page));
            assert!(count(&page) > items);
        }
        assert!(open(&Place::Browse(crate::EXPLORE.into(), None)).unwrap().shelves.iter().any(|s| s.more.is_some()));
    }

    #[test] fn queue_takes_each_song_once() {
        let s = |id: &str| Song { id: id.into(), ..Default::default() };
        assert_eq!(new_songs(&[s("a")], vec![s("a"), s("b"), s("b"), s("c")]), [s("b"), s("c")]);
    }

    #[test] fn small_parts() {
        assert_eq!(without_tag(b"ID3\x04\0\0\0\0\0\x02..song"), b"song");
        assert_eq!(without_tag(b"song"), b"song");
        assert_eq!(sized("https://x/abc=w60-h60-l90-rj", 200), "https://x/abc=w200-h200-l90-rj");
        assert_eq!(sized("https://i.ytimg.com/vi/a/mqdefault.jpg", 200), "https://i.ytimg.com/vi/a/mqdefault.jpg");
        assert!(friendly("Sign in to confirm your age").contains("age-restricted"));
        assert!(friendly("Sign in to confirm you’re not a bot").contains("bot check"));
    }
}
