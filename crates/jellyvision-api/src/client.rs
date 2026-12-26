use crate::{
    ApiError, AuthResult, ImageRef, Item, ItemPage, MediaSegment, MediaSource, PlaybackInfo, PlaybackReport,
    PublicInfo, QuickConnect, SegmentPage, Session, Timer, User, UserData,
};
use bytes::Bytes;
use reqwest::{Method, RequestBuilder, Url};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

/// What a grid or list needs.
const LIST_FIELDS: &str = "SortName,Overview,Genres,Studios,DateCreated,ParentId,ChildCount,Width,Height";
/// What a detail page needs on top.
const DETAIL_FIELDS: &str = "SortName,Overview,Genres,Studios,DateCreated,ParentId,ChildCount,Width,Height,People,Taglines,\
     MediaSources,Chapters,Trickplay,RemoteTrailers";

/// How this installation introduces itself to the server.
#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub id: String,
    pub version: String,
}

/// A connection to one server, signed in or not. Cheap to clone.
#[derive(Clone)]
pub struct Client(Arc<Inner>);

struct Inner {
    http: reqwest::Client,
    base: Url,
    device: Device,
    /// `(user id, token)` once signed in.
    session: Option<(String, String)>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("signed_in", &self.0.session.is_some()).finish_non_exhaustive()
    }
}

/// Accepts what people type: `media.local`, `192.168.1.4:8096`, `https://host/jellyfin/`.
pub fn normalize_server_url(input: &str) -> Result<Url, ApiError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ApiError::BadUrl);
    }
    let full = if input.contains("://") { input.to_owned() } else { format!("http://{input}") };
    let mut url = Url::parse(&full).map_err(|_| ApiError::BadUrl)?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(ApiError::BadUrl);
    }
    // A pasted web client address carries a page (`/web/index.html#/home`): keep the server part.
    url.set_query(None);
    url.set_fragment(None);
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).take_while(|s| *s != "web").collect();
    // `Url::join` drops the last segment unless the base ends in a slash.
    let path = segments.iter().fold(String::from("/"), |path, s| path + s + "/");
    url.set_path(&path);
    Ok(url)
}

const AGENT: &str = concat!("JellyVision/", env!("CARGO_PKG_VERSION"));
const CONNECT: Duration = Duration::from_secs(6);

/// A page of the library. `None` leaves the server's default.
#[derive(Clone, Debug, Default)]
pub struct ItemQuery<'a> {
    pub parent: Option<&'a str>,
    pub kinds: &'a str,
    pub start: usize,
    pub limit: usize,
    /// Only items whose metadata was saved since this ISO 8601 time.
    pub changed_since: Option<&'a str>,
    /// Only items whose watched state or metadata was saved for this user since this time.
    pub user_changed_since: Option<&'a str>,
    /// Ids alone, for finding out what was deleted.
    pub ids_only: bool,
}

impl Client {
    pub fn new(server: Url, device: Device) -> Result<Self, ApiError> {
        let http = reqwest::Client::builder()
            .user_agent(AGENT)
            .connect_timeout(CONNECT)
            // Per read, not per request: a slow but moving download is fine, a stalled one isn't.
            .read_timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self(Arc::new(Inner { http, base: server, device, session: None })))
    }

    /// The same connection pool, signed in as `user`.
    pub fn signed_in(&self, user: impl Into<String>, token: impl Into<String>) -> Self {
        Self(Arc::new(Inner {
            http: self.0.http.clone(),
            base: self.0.base.clone(),
            device: self.0.device.clone(),
            session: Some((user.into(), token.into())),
        }))
    }

    pub fn server_url(&self) -> &Url {
        &self.0.base
    }

    fn user(&self) -> Result<&str, ApiError> {
        self.0.session.as_ref().map(|(u, _)| u.as_str()).ok_or(ApiError::Unauthorized)
    }

    /// The `Authorization` header's value: the only place a token is ever put.
    pub(crate) fn authorization(&self) -> String {
        // The header is a list of quoted strings, so a quote in a computer's name would end it.
        let clean = |s: &str| {
            s.chars().filter(|c| c.is_ascii_graphic() && *c != '"' && *c != ',' || *c == ' ').collect::<String>()
        };
        let d = &self.0.device;
        let mut out = format!(
            r#"MediaBrowser Client="JellyVision", Device="{}", DeviceId="{}", Version="{}""#,
            clean(&d.name),
            clean(&d.id),
            clean(&d.version),
        );
        if let Some((_, token)) = &self.0.session {
            out.push_str(&format!(r#", Token="{}""#, clean(token)));
        }
        out
    }

    fn url(&self, path: &str) -> Result<Url, ApiError> {
        self.0.base.join(path.trim_start_matches('/')).map_err(|_| ApiError::BadUrl)
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> Result<RequestBuilder, ApiError> {
        Ok(self.0.http.request(method, self.url(path)?).header("Authorization", self.authorization()))
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, ApiError> {
        Ok(self.request(Method::GET, path)?.query(query).send().await?.error_for_status()?.json().await?)
    }

    pub(crate) fn address(&self, path: &str) -> Result<Url, ApiError> {
        self.url(path)
    }

    /// For the socket: an HTTP/2 connection can't become one, and silence on it is no failure.
    pub(crate) fn calling(&self) -> Result<reqwest::Client, ApiError> {
        let http = reqwest::Client::builder().user_agent(AGENT).connect_timeout(CONNECT).http1_only();
        Ok(http.build()?)
    }

    async fn send(&self, method: Method, path: &str) -> Result<(), ApiError> {
        self.request(method, path)?.send().await?.error_for_status()?;
        Ok(())
    }

    // ---- Connecting and signing in ----

    pub async fn public_info(&self) -> Result<PublicInfo, ApiError> {
        self.get("System/Info/Public", &[]).await
    }

    pub async fn sign_in(&self, name: &str, password: &str) -> Result<AuthResult, ApiError> {
        let body = json!({ "Username": name, "Pw": password });
        let request = self.request(Method::POST, "Users/AuthenticateByName")?.json(&body);
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    /// Those the server lets everybody see before they have signed in.
    pub async fn public_users(&self) -> Result<Vec<User>, ApiError> {
        self.get("Users/Public", &[]).await
    }

    pub async fn quick_connect_enabled(&self) -> Result<bool, ApiError> {
        self.get("QuickConnect/Enabled", &[]).await
    }

    pub async fn quick_connect_start(&self) -> Result<QuickConnect, ApiError> {
        let request = self.request(Method::POST, "QuickConnect/Initiate")?;
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    pub async fn quick_connect_poll(&self, secret: &str) -> Result<QuickConnect, ApiError> {
        self.get("QuickConnect/Connect", &[("secret", secret)]).await
    }

    pub async fn quick_connect_finish(&self, secret: &str) -> Result<AuthResult, ApiError> {
        let body = json!({ "Secret": secret });
        let request = self.request(Method::POST, "Users/AuthenticateWithQuickConnect")?.json(&body);
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    pub async fn sign_out(&self) -> Result<(), ApiError> {
        self.send(Method::POST, "Sessions/Logout").await
    }

    // ---- Browsing ----

    pub async fn views(&self) -> Result<Vec<Item>, ApiError> {
        Ok(self.get::<ItemPage>("UserViews", &[("userId", self.user()?)]).await?.items)
    }

    pub async fn items(&self, q: &ItemQuery<'_>) -> Result<ItemPage, ApiError> {
        let (start, limit) = (q.start.to_string(), q.limit.to_string());
        let mut query = vec![
            ("userId", self.user()?),
            ("recursive", "true"),
            ("includeItemTypes", q.kinds),
            ("startIndex", &start),
            ("limit", &limit),
            // A stable order, so pages don't shift under a sync that's still running.
            ("sortBy", "DateCreated,SortName"),
            ("sortOrder", "Ascending"),
        ];
        if q.ids_only {
            query.extend([("enableImages", "false"), ("enableUserData", "false")]);
        } else {
            query.extend([("fields", LIST_FIELDS), ("enableImageTypes", "Primary,Backdrop,Thumb,Logo")]);
        }
        query.extend(q.parent.map(|p| ("parentId", p)));
        query.extend(q.changed_since.map(|t| ("minDateLastSaved", t)));
        query.extend(q.user_changed_since.map(|t| ("minDateLastSavedForUser", t)));
        self.get("Items", &query).await
    }

    pub async fn item(&self, id: &str) -> Result<Item, ApiError> {
        self.get(&format!("Items/{id}"), &[("userId", self.user()?), ("fields", DETAIL_FIELDS)]).await
    }

    /// The titles in a collection, in the order it is set to show them.
    pub async fn collection(&self, id: &str) -> Result<Vec<Item>, ApiError> {
        let query = [("userId", self.user()?), ("parentId", id), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    /// The photos, videos and albums in an album of photos.
    pub async fn photos_in(&self, album: &str) -> Result<Vec<Item>, ApiError> {
        let query = [
            ("userId", self.user()?),
            ("parentId", album),
            ("includeItemTypes", "Photo,Video,PhotoAlbum"),
            ("sortBy", "IsFolder,SortName"),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    // ---- Music ----

    pub async fn album_artists(&self, library: &str) -> Result<Vec<Item>, ApiError> {
        let query = [("userId", self.user()?), ("parentId", library), ("sortBy", "SortName"), ("fields", "SortName")];
        Ok(self.get::<ItemPage>("Artists/AlbumArtists", &query).await?.items)
    }

    /// An album's songs, disc after disc.
    pub async fn songs_of(&self, album: &str) -> Result<Vec<Item>, ApiError> {
        let query = [
            ("userId", self.user()?),
            ("parentId", album),
            ("includeItemTypes", "Audio"),
            ("recursive", "true"),
            ("sortBy", "ParentIndexNumber,IndexNumber,SortName"),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    /// An artist's albums, newest first.
    pub async fn albums_by(&self, artist: &str) -> Result<Vec<Item>, ApiError> {
        let query = [
            ("userId", self.user()?),
            ("albumArtistIds", artist),
            ("includeItemTypes", "MusicAlbum"),
            ("recursive", "true"),
            ("sortBy", "ProductionYear,SortName"),
            ("sortOrder", "Descending"),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    pub async fn songs_by(&self, artist: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [
            ("userId", self.user()?),
            ("artistIds", artist),
            ("includeItemTypes", "Audio"),
            ("recursive", "true"),
            ("limit", &*limit),
            ("sortBy", "Album,ParentIndexNumber,IndexNumber"),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    /// Songs that go well with a song, an album or an artist, as the server sees it.
    pub async fn mix(&self, id: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("limit", &*limit), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>(&format!("Items/{id}/InstantMix"), &query).await?.items)
    }

    pub async fn lyrics(&self, song: &str) -> Result<crate::Lyrics, ApiError> {
        self.get(&format!("Audio/{song}/Lyrics"), &[]).await
    }

    pub async fn search_artists(&self, text: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("searchTerm", text), ("limit", &*limit)];
        Ok(self.get::<ItemPage>("Artists", &query).await?.items)
    }

    // ---- Playlists ----

    pub async fn playlists(&self) -> Result<Vec<Item>, ApiError> {
        let query = [
            ("userId", self.user()?),
            ("includeItemTypes", "Playlist"),
            ("recursive", "true"),
            ("sortBy", "SortName"),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    pub async fn playlist(&self, id: &str) -> Result<Vec<Item>, ApiError> {
        let query = [("userId", self.user()?), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>(&format!("Playlists/{id}/Items"), &query).await?.items)
    }

    /// A series or an album goes in as all that is in it.
    pub async fn create_playlist(&self, name: &str, items: &[String]) -> Result<(), ApiError> {
        let body = json!({ "Name": name, "Ids": items, "UserId": self.user()? });
        self.request(Method::POST, "Playlists")?.json(&body).send().await?.error_for_status()?;
        Ok(())
    }

    pub async fn add_to_playlist(&self, id: &str, items: &[String]) -> Result<(), ApiError> {
        let query = [("ids", items.join(",")), ("userId", self.user()?.to_owned())];
        let request = self.request(Method::POST, &format!("Playlists/{id}/Items"))?.query(&query);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    /// `entry` is an item's [`Item::playlist_item_id`].
    pub async fn remove_from_playlist(&self, id: &str, entry: &str) -> Result<(), ApiError> {
        let request = self.request(Method::DELETE, &format!("Playlists/{id}/Items"))?.query(&[("entryIds", entry)]);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    pub async fn move_in_playlist(&self, id: &str, entry: &str, to: usize) -> Result<(), ApiError> {
        self.send(Method::POST, &format!("Playlists/{id}/Items/{entry}/Move/{to}")).await
    }

    /// Everything a person had a part in, newest first. Episodes are left to their series.
    pub async fn titles_with(&self, person: &str) -> Result<Vec<Item>, ApiError> {
        let query = [
            ("userId", self.user()?),
            ("personIds", person),
            ("recursive", "true"),
            ("includeItemTypes", "Movie,Series,Video,MusicVideo"),
            ("sortBy", "PremiereDate,ProductionYear,SortName"),
            ("sortOrder", "Descending"),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    /// Items of `kinds` whose name matches `text`.
    pub async fn search(&self, text: &str, kinds: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [
            ("userId", self.user()?),
            ("searchTerm", text),
            ("recursive", "true"),
            ("includeItemTypes", kinds),
            ("limit", &*limit),
            ("fields", LIST_FIELDS),
        ];
        Ok(self.get::<ItemPage>("Items", &query).await?.items)
    }

    pub async fn search_people(&self, text: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("searchTerm", text), ("limit", &*limit)];
        Ok(self.get::<ItemPage>("Persons", &query).await?.items)
    }

    /// What was begun of a kind of media: "Video", "Audio" or "Book".
    pub async fn resume(&self, media: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("limit", &*limit), ("mediaTypes", media), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>("UserItems/Resume", &query).await?.items)
    }

    pub async fn next_up(&self, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [
            ("userId", self.user()?),
            ("limit", &*limit),
            ("fields", LIST_FIELDS),
            // Half-watched episodes are already in Continue Watching.
            ("enableResumable", "false"),
        ];
        Ok(self.get::<ItemPage>("Shows/NextUp", &query).await?.items)
    }

    pub async fn latest(&self, library: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("parentId", library), ("limit", &*limit), ("fields", LIST_FIELDS)];
        self.get("Items/Latest", &query).await
    }

    pub async fn similar(&self, id: &str, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("limit", &*limit), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>(&format!("Items/{id}/Similar"), &query).await?.items)
    }

    /// Trailers first, then what else came with it: scenes left out, how it was made.
    pub async fn extras(&self, id: &str) -> Result<Vec<Item>, ApiError> {
        let query = [("userId", self.user()?)];
        let (trailers, features) = (format!("Items/{id}/LocalTrailers"), format!("Items/{id}/SpecialFeatures"));
        let (trailers, features) =
            tokio::join!(self.get::<Vec<Item>>(&trailers, &query), self.get::<Vec<Item>>(&features, &query));
        let mut all = trailers?;
        all.extend(features?);
        Ok(all)
    }

    pub async fn seasons(&self, series: &str) -> Result<Vec<Item>, ApiError> {
        let query = [("userId", self.user()?), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>(&format!("Shows/{series}/Seasons"), &query).await?.items)
    }

    pub async fn episodes(&self, series: &str) -> Result<Vec<Item>, ApiError> {
        let query = [("userId", self.user()?), ("fields", LIST_FIELDS)];
        Ok(self.get::<ItemPage>(&format!("Shows/{series}/Episodes"), &query).await?.items)
    }

    pub async fn image(&self, image: &ImageRef) -> Result<Bytes, ApiError> {
        if let crate::ImageKind::Trickplay { sheet, .. } = image.kind {
            let path = format!("Videos/{}/Trickplay/{}/{sheet}.jpg", image.item, image.width);
            let request = self.request(Method::GET, &path)?.query(&[("mediaSourceId", &*image.tag)]);
            return Ok(request.send().await?.error_for_status()?.bytes().await?);
        }
        if image.kind == crate::ImageKind::User {
            // Those come as they were uploaded.
            let request = self.request(Method::GET, "UserImage")?;
            let request = request.query(&[("userId", &*image.item), ("tag", &*image.tag)]);
            return Ok(request.send().await?.error_for_status()?.bytes().await?);
        }
        let width = image.width.to_string();
        // Logos need their transparency; everything else is smallest as WebP.
        let format = if image.kind == crate::ImageKind::Logo { "Png" } else { "Webp" };
        let query = [("tag", &*image.tag), ("maxWidth", &*width), ("quality", "90"), ("format", format)];
        let path = format!("Items/{}/Images/{}", image.item, image.kind.as_str());
        let answer = self.request(Method::GET, &path)?.query(&query).send().await?.error_for_status()?;
        Ok(answer.bytes().await?)
    }

    // ---- The user's marks ----

    pub async fn set_favorite(&self, id: &str, on: bool) -> Result<UserData, ApiError> {
        self.mark(&format!("UserFavoriteItems/{id}"), on).await
    }

    pub async fn set_played(&self, id: &str, on: bool) -> Result<UserData, ApiError> {
        self.mark(&format!("UserPlayedItems/{id}"), on).await
    }

    /// How far somebody has come in something that isn't played, such as a book.
    pub async fn save_position(&self, id: &str, ticks: i64) -> Result<UserData, ApiError> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let body = json!({ "PlaybackPositionTicks": ticks, "Played": false,
            "LastPlayedDate": crate::stamp(now.as_secs() as i64) });
        let request = self.request(Method::POST, &format!("UserItems/{id}/UserData"))?;
        let request = request.query(&[("userId", self.user()?)]).json(&body);
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    /// The file of an item, as it is on the server.
    pub async fn download(&self, id: &str) -> Result<Download, ApiError> {
        let response = self.request(Method::GET, &format!("Items/{id}/Download"))?.send().await?.error_for_status()?;
        Ok(Download { status: response.status().as_u16(), headers: Vec::new(), response })
    }

    async fn mark(&self, path: &str, on: bool) -> Result<UserData, ApiError> {
        let method = if on { Method::POST } else { Method::DELETE };
        let request = self.request(method, path)?.query(&[("userId", self.user()?)]);
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    // ---- Playback ----

    /// Asks the server how `id` can be played. libmpv decodes practically everything, so the
    /// profile offers direct play for all containers and keeps HLS only as the way out.
    ///
    /// With `streams`, the server converts the file, with exactly those streams in it.
    pub async fn playback_info(
        &self,
        id: &str,
        max_bitrate: Option<u64>,
        allow_direct: bool,
        streams: Option<&Streams<'_>>,
    ) -> Result<PlaybackInfo, ApiError> {
        let allow_direct = allow_direct && streams.is_none();
        let direct = if allow_direct { json!([{ "Type": "Video" }, { "Type": "Audio" }]) } else { json!([]) };
        let mut subtitles: Vec<_> = ["ass", "ssa", "srt", "subrip", "vtt", "pgssub", "dvdsub", "dvbsub"]
            .iter()
            .flat_map(|f| ["Embed", "External"].map(|method| json!({ "Format": f, "Method": method })))
            .collect();
        if streams.is_some() {
            // Servers can't take these pictures out of a video as a file of their own, only draw
            // them into it. Saying so here is what makes them offer that.
            subtitles.retain(|s| s["Format"] != "dvdsub" && s["Format"] != "dvbsub");
        }
        let mut body = json!({
            "UserId": self.user()?,
            "MaxStreamingBitrate": max_bitrate.unwrap_or(400_000_000),
            "EnableDirectPlay": allow_direct,
            "EnableDirectStream": allow_direct,
            "EnableTranscoding": true,
            "AutoOpenLiveStream": true,
            "DeviceProfile": {
                "Name": "JellyVision",
                "MaxStreamingBitrate": max_bitrate.unwrap_or(400_000_000),
                "DirectPlayProfiles": direct,
                "TranscodingProfiles": [{
                    "Type": "Video", "Protocol": "hls", "Container": "ts", "Context": "Streaming",
                    "VideoCodec": "h264,hevc", "AudioCodec": "aac,ac3,eac3", "MaxAudioChannels": "8"
                }, {
                    "Type": "Audio", "Protocol": "hls", "Container": "ts", "Context": "Streaming",
                    "AudioCodec": "aac", "MaxAudioChannels": "2"
                }],
                "SubtitleProfiles": subtitles,
            },
        });
        if let Some(s) = streams {
            body["MediaSourceId"] = json!(s.source);
            body["AudioStreamIndex"] = json!(s.audio);
            // Without a number the server would pick one itself, and may draw it into the picture.
            body["SubtitleStreamIndex"] = json!(s.subtitle.unwrap_or(-1));
            if let Some(live) = s.live {
                // Else the server would tune in once more.
                body["LiveStreamId"] = json!(live);
            }
        }
        let request = self.request(Method::POST, &format!("Items/{id}/PlaybackInfo"))?.json(&body);
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    /// Has the server stop converting for `session`, which nobody is watching any more.
    pub async fn stop_converting(&self, session: &str) -> Result<(), ApiError> {
        let query = [("deviceId", &*self.0.device.id), ("playSessionId", session)];
        let request = self.request(Method::DELETE, "Videos/ActiveEncodings")?.query(&query);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    pub(crate) async fn tell_group(&self, path: &str, body: &serde_json::Value) -> Result<(), ApiError> {
        let request = self.request(Method::POST, &format!("SyncPlay/{path}"))?.json(body);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    // ---- Other devices ----

    /// Tells the server what this app can play and be told to do.
    pub async fn announce(&self) -> Result<(), ApiError> {
        let body = json!({
            "PlayableMediaTypes": ["Audio", "Video"],
            "SupportedCommands": crate::socket::ORDERS,
            "SupportsMediaControl": true,
            "SupportsPersistentIdentifier": true,
        });
        self.request(Method::POST, "Sessions/Capabilities/Full")?.json(&body).send().await?.error_for_status()?;
        Ok(())
    }

    /// Those this user may give orders to, without this one.
    pub async fn sessions(&self) -> Result<Vec<Session>, ApiError> {
        let query = [("controllableByUserId", self.user()?), ("activeWithinSeconds", "960")];
        let mut all: Vec<Session> = self.get("Sessions", &query).await?;
        all.retain(|s| s.supports_remote_control && s.device_id != self.0.device.id);
        Ok(all)
    }

    /// Has another device play something. A series or an album counts for all that is in it.
    pub async fn play_on(&self, session: &str, items: &[String], start: i64) -> Result<(), ApiError> {
        let (items, start) = (items.join(","), start.to_string());
        let query = [("playCommand", "PlayNow"), ("itemIds", &*items), ("startPositionTicks", &*start)];
        let request = self.request(Method::POST, &format!("Sessions/{session}/Playing"))?.query(&query);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    /// One of "PlayPause", "Stop", "NextTrack", "PreviousTrack".
    pub async fn steer(&self, session: &str, command: &str) -> Result<(), ApiError> {
        self.send(Method::POST, &format!("Sessions/{session}/Playing/{command}")).await
    }

    pub async fn set_volume_on(&self, session: &str, percent: i32) -> Result<(), ApiError> {
        let body = json!({ "Name": "SetVolume", "Arguments": { "Volume": percent.to_string() } });
        let request = self.request(Method::POST, &format!("Sessions/{session}/Command"))?.json(&body);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    /// In the order asked for. Those that are gone, or not for this user, are left out.
    pub async fn items_by_id(&self, ids: &[String]) -> Result<Vec<Item>, ApiError> {
        let mut found = Vec::new();
        // An address only gets so long.
        for some in ids.chunks(100) {
            let query = [("userId", self.user()?), ("ids", &some.join(",")), ("fields", LIST_FIELDS)];
            found.extend(self.get::<ItemPage>("Items", &query).await?.items);
        }
        Ok(ids.iter().filter_map(|id| found.iter().find(|i| i.id == *id).cloned()).collect())
    }

    // ---- Live television ----

    /// Favourites first, then by number.
    pub async fn channels(&self, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("enableFavoriteSorting", "true"), ("limit", &limit)];
        Ok(self.get::<ItemPage>("LiveTv/Channels", &query).await?.items)
    }

    /// What is on, on any channel, at some time between the two, which are as [`stamp`] writes them.
    pub async fn programmes(&self, from: &str, to: &str) -> Result<Vec<Item>, ApiError> {
        let query = [
            ("userId", self.user()?),
            ("minEndDate", from),
            ("maxStartDate", to),
            ("sortBy", "StartDate"),
            ("fields", "Overview"),
            ("enableImages", "false"),
            ("enableUserData", "false"),
            ("enableTotalRecordCount", "false"),
        ];
        Ok(self.get::<ItemPage>("LiveTv/Programs", &query).await?.items)
    }

    pub async fn recordings(&self, limit: usize) -> Result<Vec<Item>, ApiError> {
        let limit = limit.to_string();
        let query = [("userId", self.user()?), ("fields", LIST_FIELDS), ("limit", &limit)];
        Ok(self.get::<ItemPage>("LiveTv/Recordings", &query).await?.items)
    }

    /// Single broadcasts to be recorded, or whole series.
    pub async fn timers(&self, series: bool) -> Result<Vec<Timer>, ApiError> {
        Ok(self.get::<TimerPage>(timers_at(series), &[]).await?.items)
    }

    /// Has the server record a programme, or every one of its series, the way it is set up to.
    pub async fn record(&self, programme: &str, series: bool) -> Result<(), ApiError> {
        let plan: serde_json::Value = self.get("LiveTv/Timers/Defaults", &[("programId", programme)]).await?;
        self.request(Method::POST, timers_at(series))?.json(&plan).send().await?.error_for_status()?;
        Ok(())
    }

    pub async fn cancel_timer(&self, id: &str, series: bool) -> Result<(), ApiError> {
        self.send(Method::DELETE, &format!("{}/{id}", timers_at(series))).await
    }

    /// Lets go of a channel, for others to use the tuner.
    pub async fn close_live(&self, id: &str) -> Result<(), ApiError> {
        let request = self.request(Method::POST, "LiveStreams/Close")?.query(&[("liveStreamId", id)]);
        request.send().await?.error_for_status()?;
        Ok(())
    }

    /// The original file, byte for byte. Authorised by header.
    pub fn direct_url(&self, item: &Item, source: &MediaSource, session: Option<&str>) -> Result<Url, ApiError> {
        let kind = if item.kind.is_sound() { "Audio" } else { "Videos" };
        let mut url = self.url(&format!("{kind}/{}/stream", item.id))?;
        let mut q = url.query_pairs_mut();
        q.append_pair("static", "true").append_pair("mediaSourceId", &source.id);
        if let Some(session) = session {
            q.append_pair("playSessionId", session);
        }
        if let Some(live) = &source.live_stream_id {
            q.append_pair("liveStreamId", live);
        }
        drop(q);
        Ok(url)
    }

    /// Resolves an address the server gave relative to itself (a transcode, a subtitle file).
    pub fn resolve(&self, relative: &str) -> Result<Url, ApiError> {
        let url = self.url(relative)?;
        // The token is sent along, so an address must never lead elsewhere.
        if url.origin() == self.0.base.origin() { Ok(url) } else { Err(ApiError::BadUrl) }
    }

    /// Opens a media file for streaming. `path` is absolute on the server, query included.
    pub async fn media(&self, path: &str, range: Option<&str>) -> Result<Download, ApiError> {
        let mut url = self.0.base.clone();
        let (path, query) = path.split_once('?').map_or((path, None), |(p, q)| (p, Some(q)));
        // Setting the parts, unlike joining, can't be talked into another host.
        url.set_path(path);
        url.set_query(query);
        let mut request = self
            .0
            .http
            .get(url)
            .header("Authorization", self.authorization())
            // Positions in the file have to mean the file, not a compressed copy.
            .header("Accept-Encoding", "identity");
        if let Some(range) = range {
            request = request.header("Range", range);
        }
        let response = request.send().await?;
        let headers = ["content-type", "content-length", "content-range", "accept-ranges"]
            .into_iter()
            .filter_map(|name| Some((name, response.headers().get(name)?.to_str().ok()?.to_owned())))
            .collect();
        Ok(Download { status: response.status().as_u16(), headers, response })
    }

    pub async fn segments(&self, id: &str) -> Result<Vec<MediaSegment>, ApiError> {
        Ok(self.get::<SegmentPage>(&format!("MediaSegments/{id}"), &[]).await?.items)
    }

    pub async fn report_start(&self, report: &PlaybackReport) -> Result<(), ApiError> {
        self.report("Sessions/Playing", report).await
    }

    pub async fn report_progress(&self, report: &PlaybackReport) -> Result<(), ApiError> {
        self.report("Sessions/Playing/Progress", report).await
    }

    pub async fn report_stop(&self, report: &PlaybackReport) -> Result<(), ApiError> {
        self.report("Sessions/Playing/Stopped", report).await
    }

    async fn report(&self, path: &str, report: &PlaybackReport) -> Result<(), ApiError> {
        self.request(Method::POST, path)?.json(report).send().await?.error_for_status()?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TimerPage {
    items: Vec<Timer>,
}

fn timers_at(series: bool) -> &'static str {
    if series { "LiveTv/SeriesTimers" } else { "LiveTv/Timers" }
}

/// What goes into a converted video, by the numbers the streams have in the file.
#[derive(Clone, Copy, Debug)]
pub struct Streams<'a> {
    pub source: &'a str,
    pub audio: Option<i32>,
    pub subtitle: Option<i32>,
    /// Of a channel that is tuned in to already.
    pub live: Option<&'a str>,
}

/// A media file on its way.
pub struct Download {
    pub status: u16,
    /// The ones that matter to a player.
    pub headers: Vec<(&'static str, String)>,
    response: reqwest::Response,
}

impl Download {
    /// In bytes, if the server says so in advance.
    pub fn size(&self) -> Option<u64> {
        self.response.content_length()
    }

    pub async fn chunk(&mut self) -> Result<Option<Bytes>, ApiError> {
        Ok(self.response.chunk().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(url: &str) -> Client {
        let device = Device { name: "Bob's \"PC\", ü".into(), id: "d1".into(), version: "0.1".into() };
        Client::new(normalize_server_url(url).unwrap(), device).unwrap()
    }

    #[test]
    fn server_addresses_are_accepted_as_people_type_them() {
        let ok = |s: &str| normalize_server_url(s).unwrap().to_string();
        assert_eq!(ok("media.local:8096"), "http://media.local:8096/");
        assert_eq!(ok(" https://example.com/jellyfin/ "), "https://example.com/jellyfin/");
        assert_eq!(ok("https://example.com/jellyfin/web/index.html#/home"), "https://example.com/jellyfin/");
        assert_eq!(ok("https://example.com/website"), "https://example.com/website/");
        for bad in ["", "   ", "ftp://example.com", "http://"] {
            assert!(normalize_server_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_base_path_survives_joining() {
        let c = client("https://example.com/jellyfin");
        assert_eq!(c.url("/Items/1").unwrap().as_str(), "https://example.com/jellyfin/Items/1");
    }

    #[test]
    fn the_authorization_header_cannot_be_broken_by_a_device_name() {
        let header = client("http://h").signed_in("u", "tok").authorization();
        assert_eq!(
            header,
            r#"MediaBrowser Client="JellyVision", Device="Bob's PC ", DeviceId="d1", Version="0.1", Token="tok""#
        );
    }

    #[test]
    fn the_token_never_enters_a_url_or_leaves_for_another_host() {
        let c = client("http://h:8096").signed_in("u", "secret-token");
        let source = MediaSource { id: "s".into(), ..Default::default() };
        assert!(!c.direct_url(&crate::Item::default(), &source, Some("p")).unwrap().as_str().contains("secret-token"));
        assert!(c.resolve("/videos/1/master.m3u8?x=1").is_ok());
        assert!(c.resolve("http://elsewhere.example/sub.srt").is_err());
    }

    #[test]
    fn sparse_and_null_fields_still_make_an_item() {
        let item: Item = serde_json::from_str(
            r#"{"Id":"1","Name":"A","Type":"SomethingNew","Genres":null,"UserData":null,"ImageTags":null}"#,
        )
        .unwrap();
        assert_eq!((item.kind, item.genres.len(), item.progress()), (crate::ItemKind::Other, 0, 0.0));
    }
}
