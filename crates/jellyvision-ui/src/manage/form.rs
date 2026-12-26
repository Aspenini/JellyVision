//! The server's settings as forms. What can be set is said in tables; a setting that a server
//! doesn't have isn't shown, so they fit older and newer ones alike.

use super::{Thing, ask::KINDS};
use crate::lang::{later, tr, trf};
use crate::parts::{self, Room, button, choices, toggle, toggles};
use crate::state::Ui;
use crate::theme::font;
use rune::{El, Tx, row, text};
use serde_json::{Value, json};
use std::borrow::Cow;

type Text = Cow<'static, str>;

#[derive(Clone)]
pub(super) struct Field {
    /// Where it is in the document.
    at: Text,
    name: Text,
    about: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Flag,
    Text,
    /// Never shown, only replaced.
    Secret,
    /// Between these two.
    Number(f64, f64),
    /// Bits per second in the document, millions of them on the page. None is no limit.
    Speed,
    Pick(&'static [(&'static str, &'static str)]),
    Days(&'static [(i64, &'static str)]),
    /// Some of these.
    Several(&'static [(&'static str, &'static str)]),
    /// Lines of text, with commas between them.
    Lines,
}

const fn f(at: &'static str, name: &'static str, about: &'static str, kind: Kind) -> Field {
    Field { at: Cow::Borrowed(at), name: Cow::Borrowed(name), about, kind }
}

pub(super) type Group = (&'static str, &'static [Field]);

/// The parts the server's settings come in: its name for one, ours, and what is in it.
pub(super) struct Area {
    pub part: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub groups: &'static [Group],
    /// Said once it was saved, if the server only listens at its start.
    pub restart: bool,
}

use Kind::{Days, Flag, Lines, Number, Pick, Secret, Several, Speed, Text as Words};

const ANY: f64 = 1e12;

pub(super) const AREAS: [Area; 5] = [
    Area {
        part: "",
        name: later("General"),
        about: later("Its name, languages, and what it keeps for how long."),
        restart: false,
        groups: &[
            (
                later("Server"),
                &[
                    f("/ServerName", later("Name"), later("What apps show for it."), Words),
                    f(
                        "/PreferredMetadataLanguage",
                        later("Language of descriptions"),
                        later("Two letters, such as en or de. Libraries can have their own."),
                        Words,
                    ),
                    f(
                        "/MetadataCountryCode",
                        later("Country"),
                        later("Two letters, such as GB. Decides on age ratings."),
                        Words,
                    ),
                    f(
                        "/QuickConnectAvailable",
                        later("Quick Connect"),
                        later("Signing in with a code that is confirmed on another device."),
                        Flag,
                    ),
                ],
            ),
            (
                later("Going on where you left"),
                &[
                    f(
                        "/MinResumePct",
                        later("Counts as started after"),
                        later("Percent of a title."),
                        Number(0.0, 100.0),
                    ),
                    f(
                        "/MaxResumePct",
                        later("Counts as watched after"),
                        later("Percent of a title."),
                        Number(1.0, 100.0),
                    ),
                    f(
                        "/MinResumeDurationSeconds",
                        later("Shortest title to go on with"),
                        later("Seconds. Shorter ones always start at the beginning."),
                        Number(0.0, ANY),
                    ),
                    f(
                        "/MinAudiobookResume",
                        later("Audiobooks count as started after"),
                        later("Minutes."),
                        Number(0.0, ANY),
                    ),
                    f(
                        "/MaxAudiobookResume",
                        later("Audiobooks count as heard with"),
                        later("Minutes left."),
                        Number(0.0, ANY),
                    ),
                ],
            ),
            (
                later("Libraries"),
                &[
                    f(
                        "/LibraryMonitorDelay",
                        later("Wait before looking at new files"),
                        later("Seconds, so that they can finish copying."),
                        Number(0.0, ANY),
                    ),
                    f(
                        "/LibraryScanFanoutConcurrency",
                        later("Folders looked through at once"),
                        later("0 lets the server decide."),
                        Number(0.0, 256.0),
                    ),
                    f(
                        "/LibraryMetadataRefreshConcurrency",
                        later("Titles looked up at once"),
                        later("0 lets the server decide."),
                        Number(0.0, 256.0),
                    ),
                    f(
                        "/ParallelImageEncodingLimit",
                        later("Pictures made at once"),
                        later("0 lets the server decide."),
                        Number(0.0, 256.0),
                    ),
                    f("/EnableGroupingMoviesIntoCollections", later("Show films of a collection as one"), "", Flag),
                    f("/EnableGroupingShowsIntoCollections", later("Show series of a collection as one"), "", Flag),
                    f(
                        "/DisplaySpecialsWithinSeasons",
                        later("Show specials within the season they belong to"),
                        "",
                        Flag,
                    ),
                    f("/EnableFolderView", later("Show the folders as they are, too"), "", Flag),
                    f(
                        "/EnableExternalContentInSuggestions",
                        later("Suggest titles from outside the libraries"),
                        "",
                        Flag,
                    ),
                    f("/SaveMetadataHidden", later("Hide the files it writes beside yours"), "", Flag),
                    f(
                        "/SortRemoveWords",
                        later("Words that don't count when sorting"),
                        later("With commas between them."),
                        Lines,
                    ),
                ],
            ),
            (
                later("Pictures over the time line"),
                &[
                    f("/TrickplayOptions/EnableHwAcceleration", later("Decode with the graphics card"), "", Flag),
                    f("/TrickplayOptions/EnableHwEncoding", later("Encode with the graphics card"), "", Flag),
                    f(
                        "/TrickplayOptions/EnableKeyFrameOnlyExtraction",
                        later("Only use key frames"),
                        later("Much quicker, and less even."),
                        Flag,
                    ),
                    f(
                        "/TrickplayOptions/Interval",
                        later("One picture every"),
                        later("Milliseconds."),
                        Number(1000.0, ANY),
                    ),
                    f(
                        "/TrickplayOptions/Qscale",
                        later("Quality of the pictures taken"),
                        later("2 is best, 31 is smallest."),
                        Number(2.0, 31.0),
                    ),
                    f(
                        "/TrickplayOptions/JpegQuality",
                        later("Quality of the pictures kept"),
                        later("Percent."),
                        Number(0.0, 100.0),
                    ),
                    f(
                        "/TrickplayOptions/ProcessThreads",
                        later("Processor threads for it"),
                        later("0 uses all of them."),
                        Number(0.0, 256.0),
                    ),
                ],
            ),
            (
                later("Limits and records"),
                &[
                    f(
                        "/RemoteClientBitrateLimit",
                        later("Limit for each stream over the internet"),
                        later("In Mbit/s. 0 is no limit."),
                        Speed,
                    ),
                    f(
                        "/InactiveSessionThreshold",
                        later("End paused playback after"),
                        later("Minutes. 0 never ends it."),
                        Number(0.0, ANY),
                    ),
                    f(
                        "/ActivityLogRetentionDays",
                        later("Keep the activity list for"),
                        later("Days."),
                        Number(0.0, ANY),
                    ),
                    f("/LogFileRetentionDays", later("Keep log files for"), later("Days."), Number(0.0, ANY)),
                    f("/EnableSlowResponseWarning", later("Write slow answers to the log"), "", Flag),
                    f(
                        "/SlowResponseThresholdMs",
                        later("What counts as slow"),
                        later("Milliseconds."),
                        Number(0.0, ANY),
                    ),
                    f("/AllowClientLogUpload", later("Let apps send their logs"), "", Flag),
                    f("/EnableMetrics", later("Offer measurements for Prometheus"), "", Flag),
                ],
            ),
            (
                later("Where things are kept"),
                &[
                    f(
                        "/CachePath",
                        later("Folder for the cache"),
                        later("On the server. Changes count from its next start."),
                        Words,
                    ),
                    f(
                        "/MetadataPath",
                        later("Folder for pictures and descriptions"),
                        later("On the server. What is there already isn't moved."),
                        Words,
                    ),
                ],
            ),
        ],
    },
    Area {
        part: "encoding",
        name: later("Conversion"),
        about: later("How videos are converted for devices that can't play them as they are."),
        restart: false,
        groups: &[
            (
                later("Graphics card"),
                &[
                    f(
                        "/HardwareAccelerationType",
                        later("Use it"),
                        later("It has to be one the server has, or converting stops working."),
                        Pick(&[
                            ("none", later("No")),
                            ("nvenc", "Nvidia NVENC"),
                            ("qsv", "Intel Quick Sync"),
                            ("amf", "AMD AMF"),
                            ("vaapi", "VAAPI"),
                            ("videotoolbox", "Apple VideoToolbox"),
                            ("rkmpp", "Rockchip MPP"),
                            ("v4l2m2m", "V4L2"),
                        ]),
                    ),
                    f("/VaapiDevice", later("VAAPI device"), "", Words),
                    f("/QsvDevice", later("Quick Sync device"), later("Empty lets the server decide."), Words),
                    f(
                        "/HardwareDecodingCodecs",
                        later("Decode these with it"),
                        "",
                        Several(&[
                            ("h264", "H.264"),
                            ("hevc", "HEVC"),
                            ("mpeg2video", "MPEG-2"),
                            ("mpeg4", "MPEG-4"),
                            ("vc1", "VC-1"),
                            ("vp8", "VP8"),
                            ("vp9", "VP9"),
                            ("av1", "AV1"),
                        ]),
                    ),
                    f("/EnableDecodingColorDepth10Hevc", later("HEVC with 10 bits, too"), "", Flag),
                    f("/EnableDecodingColorDepth10Vp9", later("VP9 with 10 bits, too"), "", Flag),
                    f(
                        "/EnableDecodingColorDepth10HevcRext",
                        later("HEVC range extensions with 8 and 10 bits, too"),
                        "",
                        Flag,
                    ),
                    f(
                        "/EnableDecodingColorDepth12HevcRext",
                        later("HEVC range extensions with 12 bits, too"),
                        "",
                        Flag,
                    ),
                    f("/EnableEnhancedNvdecDecoder", later("Use the better Nvidia decoder"), "", Flag),
                    f("/PreferSystemNativeHwDecoder", later("Prefer the system's own decoder"), "", Flag),
                    f("/EnableHardwareEncoding", later("Encode with it"), "", Flag),
                    f("/EnableIntelLowPowerH264HwEncoder", later("Intel low power H.264 encoder"), "", Flag),
                    f("/EnableIntelLowPowerHevcHwEncoder", later("Intel low power HEVC encoder"), "", Flag),
                ],
            ),
            (
                later("Results"),
                &[
                    f("/AllowHevcEncoding", later("Convert to HEVC where a device can play it"), "", Flag),
                    f("/AllowAv1Encoding", later("Convert to AV1 where a device can play it"), "", Flag),
                    f(
                        "/EncoderPreset",
                        later("Care taken"),
                        later("Slower looks better at the same size."),
                        Pick(&[
                            ("", later("Automatic")),
                            ("ultrafast", later("Least")),
                            ("veryfast", later("Little")),
                            ("fast", later("Some")),
                            ("medium", later("Medium")),
                            ("slow", later("Much")),
                            ("veryslow", later("Most")),
                        ]),
                    ),
                    f(
                        "/H264Crf",
                        later("Quality of H.264"),
                        later("0 to 51. Lower is better and larger; 23 is usual."),
                        Number(0.0, 51.0),
                    ),
                    f(
                        "/H265Crf",
                        later("Quality of HEVC"),
                        later("0 to 51. Lower is better and larger; 28 is usual."),
                        Number(0.0, 51.0),
                    ),
                    f(
                        "/DeinterlaceMethod",
                        later("Smoothing interlaced video"),
                        "",
                        Pick(&[("yadif", "YADIF"), ("bwdif", "BWDIF")]),
                    ),
                    f(
                        "/DeinterlaceDoubleRate",
                        later("Keep all of its movement"),
                        later("Twice as many pictures a second."),
                        Flag,
                    ),
                ],
            ),
            (
                later("HDR on screens without it"),
                &[
                    f(
                        "/EnableTonemapping",
                        later("Convert the colours"),
                        later("Without it, HDR videos look washed out there."),
                        Flag,
                    ),
                    f("/EnableVppTonemapping", later("With Intel's hardware"), "", Flag),
                    f("/EnableVideoToolboxTonemapping", later("With Apple's hardware"), "", Flag),
                    f(
                        "/TonemappingAlgorithm",
                        later("Method"),
                        "",
                        Pick(&[
                            ("none", later("None")),
                            ("clip", "Clip"),
                            ("linear", "Linear"),
                            ("gamma", "Gamma"),
                            ("reinhard", "Reinhard"),
                            ("hable", "Hable"),
                            ("mobius", "Mobius"),
                            ("bt2390", "BT.2390"),
                        ]),
                    ),
                    f(
                        "/TonemappingRange",
                        later("Range"),
                        "",
                        Pick(&[("auto", later("Automatic")), ("tv", later("Limited")), ("pc", later("Full"))]),
                    ),
                    f("/TonemappingDesat", later("Take colour out of bright parts"), "", Number(0.0, 100.0)),
                    f("/TonemappingPeak", later("Brightest point"), "", Number(0.0, 10_000.0)),
                ],
            ),
            (
                later("Sound and subtitles"),
                &[
                    f(
                        "/DownMixAudioBoost",
                        later("Louder when made stereo"),
                        later("Times as loud, from 0.5 to 3."),
                        Number(0.5, 3.0),
                    ),
                    f(
                        "/DownMixStereoAlgorithm",
                        later("How surround is made stereo"),
                        "",
                        Pick(&[
                            ("None", later("Plain")),
                            ("Dave750", "Dave750"),
                            ("NightmodeDialogue", later("Clear voices")),
                            ("Rfc7845", "RFC 7845"),
                            ("Ac4", "AC-4"),
                        ]),
                    ),
                    f("/EnableAudioVbr", later("Variable bitrate for sound"), "", Flag),
                    f(
                        "/EnableSubtitleExtraction",
                        later("Take subtitles out while playing"),
                        later("Without it, they are burned into the picture."),
                        Flag,
                    ),
                    f("/EnableFallbackFont", later("Send fonts for subtitles"), "", Flag),
                    f("/FallbackFontPath", later("Folder with those fonts"), later("On the server."), Words),
                ],
            ),
            (
                later("Load"),
                &[
                    f(
                        "/EncodingThreadCount",
                        later("Processor threads"),
                        later("-1 lets the server decide, 0 uses all of them."),
                        Number(-1.0, 256.0),
                    ),
                    f("/EnableThrottling", later("Rest when far enough ahead"), "", Flag),
                    f("/ThrottleDelaySeconds", later("Rest once ahead by"), later("Seconds."), Number(10.0, ANY)),
                    f("/EnableSegmentDeletion", later("Delete what has been watched"), "", Flag),
                    f("/SegmentKeepSeconds", later("Keep the last"), later("Seconds."), Number(10.0, ANY)),
                    f(
                        "/TranscodingTempPath",
                        later("Folder to convert in"),
                        later("On the server. It needs room."),
                        Words,
                    ),
                ],
            ),
        ],
    },
    Area {
        part: "network",
        name: later("Network"),
        about: later("Ports, addresses, and who gets in from outside."),
        restart: true,
        groups: &[
            (
                later("Getting in from outside"),
                &[
                    f(
                        "/EnableRemoteAccess",
                        later("Allow it"),
                        later("Otherwise only the home network gets in."),
                        Flag,
                    ),
                    f(
                        "/RemoteIPFilter",
                        later("Addresses the next line is about"),
                        later("With commas between them. Empty is everybody."),
                        Lines,
                    ),
                    f(
                        "/IsRemoteIPFilterBlacklist",
                        later("Keep these addresses out"),
                        later("Off lets only them in."),
                        Flag,
                    ),
                    f("/KnownProxies", later("Proxies to trust"), later("Addresses, with commas between them."), Lines),
                    f(
                        "/PublishedServerUriBySubnet",
                        later("Addresses to announce"),
                        later("Such as external=https://media.example.com."),
                        Lines,
                    ),
                ],
            ),
            (
                later("Home network"),
                &[
                    f(
                        "/LocalNetworkSubnets",
                        later("What counts as home"),
                        later("Such as 192.168.1.0/24. Empty takes every private network."),
                        Lines,
                    ),
                    f(
                        "/LocalNetworkAddresses",
                        later("Listen only on"),
                        later("Addresses of the server. Empty is all of them. A wrong one locks everybody out."),
                        Lines,
                    ),
                    f("/AutoDiscovery", later("Let apps find the server"), "", Flag),
                    f("/EnableIPv4", "IPv4", "", Flag),
                    f("/EnableIPv6", "IPv6", "", Flag),
                    f("/IgnoreVirtualInterfaces", later("Pass over virtual network cards"), "", Flag),
                    f("/VirtualInterfaceNames", later("Which those are"), later("The start of their names."), Lines),
                ],
            ),
            (
                later("Address"),
                &[
                    f("/InternalHttpPort", later("Port"), "", Number(1.0, 65535.0)),
                    f("/PublicHttpPort", later("Port seen from outside"), "", Number(1.0, 65535.0)),
                    f(
                        "/BaseUrl",
                        later("Path in the address"),
                        later("Such as /jellyfin. Everybody has to sign in with the new address then."),
                        Words,
                    ),
                ],
            ),
            (
                later("Encrypted connections"),
                &[
                    f("/EnableHttps", "HTTPS", "", Flag),
                    f("/RequireHttps", later("Only HTTPS from outside"), "", Flag),
                    f("/InternalHttpsPort", later("Port for HTTPS"), "", Number(1.0, 65535.0)),
                    f("/PublicHttpsPort", later("Port for HTTPS seen from outside"), "", Number(1.0, 65535.0)),
                    f("/CertificatePath", later("Certificate"), later("A PKCS #12 file on the server."), Words),
                    f("/CertificatePassword", later("Its password"), "", Secret),
                ],
            ),
        ],
    },
    Area {
        part: "branding",
        name: later("Sign-in page"),
        about: later("What the server's own page in a browser looks like."),
        restart: false,
        groups: &[(
            later("In a browser"),
            &[
                f("/LoginDisclaimer", later("Text below the sign-in"), "", Words),
                f("/CustomCss", later("Own styles"), later("CSS."), Words),
                f("/SplashscreenEnabled", later("Show pictures from the libraries while it starts"), "", Flag),
            ],
        )],
    },
    Area {
        part: "livetv",
        name: later("Live TV"),
        about: later("Tuners, the guide, and recordings."),
        restart: false,
        groups: &[
            (
                later("Recordings"),
                &[
                    f("/RecordingPath", later("Folder"), later("On the server."), Words),
                    f("/MovieRecordingPath", later("Folder for films"), later("Empty uses the one above."), Words),
                    f("/SeriesRecordingPath", later("Folder for series"), later("Empty uses the one above."), Words),
                    f("/PrePaddingSeconds", later("Start earlier by"), later("Seconds."), Number(0.0, ANY)),
                    f("/PostPaddingSeconds", later("End later by"), later("Seconds."), Number(0.0, ANY)),
                    f("/SaveRecordingNFO", later("Write descriptions beside them"), "", Flag),
                    f("/SaveRecordingImages", later("Write pictures beside them"), "", Flag),
                ],
            ),
            (later("Guide"), &[f("/GuideDays", later("Days to load"), "", Number(1.0, 14.0))]),
        ],
    },
];

/// Everybody's own account lacks these: nobody should lock themselves out.
const STAFF: Group = (
    later("Account"),
    &[
        f("/IsAdministrator", later("Runs the server"), later("Can do everything on these pages."), Flag),
        f("/IsDisabled", later("Locked"), later("Can't sign in."), Flag),
    ],
);

const USER: [Group; 5] = [
    (
        later("Signing in"),
        &[
            f("/IsHidden", later("Leave out of the list at the sign-in"), "", Flag),
            f("/EnableRemoteAccess", later("Can connect from outside"), "", Flag),
            f(
                "/LoginAttemptsBeforeLockout",
                later("Wrong passwords before it is locked"),
                later("0 is the usual number, -1 is no limit."),
                Number(-1.0, 1000.0),
            ),
            f("/MaxActiveSessions", later("Devices at the same time"), later("0 is no limit."), Number(0.0, 1000.0)),
        ],
    ),
    (
        later("Playback"),
        &[
            f("/EnableMediaPlayback", later("Can play"), "", Flag),
            f("/EnableVideoPlaybackTranscoding", later("Can have videos converted"), "", Flag),
            f("/EnableAudioPlaybackTranscoding", later("Can have sound converted"), "", Flag),
            f("/EnablePlaybackRemuxing", later("Can have videos repacked"), later("Without converting them."), Flag),
            f("/ForceRemoteSourceTranscoding", later("Always convert what comes from the internet"), "", Flag),
            f(
                "/RemoteClientBitrateLimit",
                later("Limit for each stream over the internet"),
                later("In Mbit/s. 0 is no limit."),
                Speed,
            ),
            f(
                "/SyncPlayAccess",
                later("Watching together"),
                "",
                Pick(&[
                    ("CreateAndJoinGroups", later("Make and join groups")),
                    ("JoinGroups", later("Join groups")),
                    ("None", later("No")),
                ]),
            ),
        ],
    ),
    (
        later("Files"),
        &[
            f("/EnableContentDownloading", later("Can have files"), later("Also needed for reading books."), Flag),
            f("/EnableContentDeletion", later("Can delete titles"), later("With their files."), Flag),
            f("/EnableCollectionManagement", later("Can change collections"), "", Flag),
            f("/EnableSubtitleManagement", later("Can change subtitles"), "", Flag),
            f("/EnableLyricManagement", later("Can change lyrics"), "", Flag),
        ],
    ),
    (
        later("Live TV"),
        &[
            f("/EnableLiveTvAccess", later("Can watch"), "", Flag),
            f("/EnableLiveTvManagement", later("Can record"), "", Flag),
        ],
    ),
    (
        later("Other devices"),
        &[
            f("/EnableRemoteControlOfOtherUsers", later("Can control other people's"), "", Flag),
            f("/EnableSharedDeviceControl", later("Can control shared ones"), "", Flag),
        ],
    ),
];

const TAGS: Group = (
    later("Tags"),
    &[
        f(
            "/AllowedTags",
            later("Only titles with one of these"),
            later("With commas between them. Empty is all titles."),
            Lines,
        ),
        f("/BlockedTags", later("No titles with any of these"), later("With commas between them."), Lines),
    ],
);

const LIBRARY: [Group; 4] = [
    (
        later("Library"),
        &[
            f("/Enabled", later("In use"), "", Flag),
            f(
                "/EnableRealtimeMonitor",
                later("Notice new files at once"),
                later("Not every kind of drive can do it."),
                Flag,
            ),
            f(
                "/PreferredMetadataLanguage",
                later("Language of descriptions"),
                later("Two letters. Empty is the server's."),
                Words,
            ),
            f("/MetadataCountryCode", later("Country"), later("Two letters. Empty is the server's."), Words),
            f(
                "/AutomaticRefreshIntervalDays",
                later("Look descriptions up again"),
                "",
                Days(&[
                    (0, later("Never")),
                    (30, later("Every 30 days")),
                    (60, later("Every 60 days")),
                    (90, later("Every 90 days")),
                ]),
            ),
            f("/SeasonZeroDisplayName", later("Name of the season with specials"), "", Words),
            f("/EnablePhotos", later("Show photos"), "", Flag),
            f("/EnableAutomaticSeriesGrouping", later("Join series that are in several folders"), "", Flag),
            f("/AutomaticallyAddToCollection", later("Put films of a series into a collection"), "", Flag),
        ],
    ),
    (
        later("What the files say"),
        &[
            f("/EnableEmbeddedTitles", later("Prefer titles from inside the files"), "", Flag),
            f("/EnableEmbeddedExtrasTitles", later("Those of extras, too"), "", Flag),
            f("/EnableEmbeddedEpisodeInfos", later("Prefer episode numbers from inside the files"), "", Flag),
            f(
                "/AllowEmbeddedSubtitles",
                later("Subtitles inside the files"),
                "",
                Pick(&[
                    ("AllowAll", later("Use all")),
                    ("AllowText", later("Only text")),
                    ("AllowImage", later("Only pictures")),
                    ("AllowNone", later("Use none")),
                ]),
            ),
            f("/PreferNonstandardArtistsTag", later("Prefer the tag ARTISTS"), "", Flag),
        ],
    ),
    (
        later("Pictures of scenes"),
        &[
            f("/EnableTrickplayImageExtraction", later("Make pictures for the time line"), "", Flag),
            f(
                "/ExtractTrickplayImagesDuringLibraryScan",
                later("While looking for new files"),
                later("Otherwise its task makes them."),
                Flag,
            ),
            f("/EnableChapterImageExtraction", later("Make pictures of chapters"), "", Flag),
            f("/ExtractChapterImagesDuringLibraryScan", later("Those while looking for new files, too"), "", Flag),
            f(
                "/EnableLUFSScan",
                later("Measure how loud music is"),
                later("For playing all of it equally loud."),
                Flag,
            ),
        ],
    ),
    (
        later("Kept beside the files"),
        &[
            f("/SaveLocalMetadata", later("Descriptions and pictures"), "", Flag),
            f("/SaveSubtitlesWithMedia", later("Subtitles"), "", Flag),
            f("/SaveLyricsWithMedia", later("Lyrics"), "", Flag),
            f("/SaveTrickplayWithMedia", later("Pictures for the time line"), "", Flag),
        ],
    ),
];

/// `MaxCastMembers` as people would write it.
fn plain(name: &str) -> String {
    let mut out = String::new();
    let letters: Vec<char> = name.chars().collect();
    for (n, c) in letters.iter().enumerate() {
        let before = n.checked_sub(1).map(|b| letters[b]);
        let starts = c.is_uppercase()
            && (before.is_some_and(|b| b.is_lowercase() || b.is_ascii_digit())
                || before.is_some() && letters.get(n + 1).is_some_and(|a| a.is_lowercase()));
        if starts {
            out.push(' ');
        }
        // Not in the middle of `URL`.
        let alone = letters.get(n + 1).is_none_or(|a| !a.is_uppercase()) && starts;
        if alone { out.extend(c.to_lowercase()) } else { out.push(if *c == '_' { ' ' } else { *c }) }
    }
    out
}

/// A form for settings nobody here has heard of: those of a plugin. The second is how many are of
/// a kind that can't be asked for.
pub(super) fn guessed(all: &Value) -> (Vec<Field>, usize) {
    let mut left = 0;
    let fields = all.as_object().into_iter().flatten().filter_map(|(name, value)| {
        let small = name.to_lowercase();
        let secret = ["password", "secret", "token", "apikey"].iter().any(|w| small.contains(w));
        let kind = match value {
            Value::Bool(_) => Flag,
            Value::Number(_) => Number(-ANY, ANY),
            Value::String(_) if secret => Secret,
            Value::String(_) => Words,
            Value::Array(all) if !all.is_empty() && all.iter().all(Value::is_string) => Lines,
            _ => {
                left += 1;
                return None;
            }
        };
        let at = format!("/{}", name.replace('~', "~0").replace('/', "~1"));
        Some(Field { at: at.into(), name: plain(name).into(), about: "", kind })
    });
    let fields = fields.collect();
    (fields, left)
}

/// What was typed, as the document wants it.
fn read(kind: Kind, typed: &str, now: &Value) -> Result<Value, String> {
    Ok(match kind {
        Number(from, to) => {
            let typed = typed.replace(',', ".").replace('−', "-");
            let number: f64 = typed.parse().map_err(|_| tr("That isn't a number.").to_owned())?;
            if !(from..=to).contains(&number) {
                return Err(if to >= ANY {
                    trf!("It has to be at least {from}.", from = from)
                } else {
                    trf!("It has to be between {from} and {to}.", from = from, to = to)
                });
            }
            match typed.parse::<i64>() {
                // Where the server has a fraction it wants one.
                Ok(whole) if !now.is_f64() => json!(whole),
                _ if now.is_i64() => return Err(tr("It has to be a whole number.").into()),
                _ => json!(number),
            }
        }
        Speed => {
            let number: f64 = typed.replace(',', ".").parse().map_err(|_| tr("That isn't a number.").to_owned())?;
            // The server counts in 32 bits.
            if !(0.0..=2000.0).contains(&number) {
                return Err(trf!("It has to be between {from} and {to}.", from = 0, to = 2000));
            }
            json!((number * 1e6) as i64)
        }
        Lines => {
            json!(typed.split([',', '\n']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>())
        }
        _ if typed.is_empty() && now.is_null() => Value::Null,
        _ => json!(typed),
    })
}

/// A value as it is shown, and typed over.
fn shown(kind: Kind, value: &Value) -> String {
    match (kind, value) {
        (Speed, v) => (v.as_f64().unwrap_or(0.0) / 1e6).to_string(),
        (_, Value::Array(all)) => all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
        (_, Value::String(text)) => text.clone(),
        (_, Value::Null) => String::new(),
        (_, other) => other.to_string(),
    }
}

/// The groups of `thing` that its document has something for.
pub(super) fn groups(s: &Ui, room: Room, thing: &Thing) -> Vec<El> {
    let own = |id: &str| s.account.as_ref().is_some_and(|a| a.user_id == id);
    match thing {
        Thing::User(id) => {
            let staff = (!own(id)).then(|| group(s, room, thing, &STAFF)).flatten();
            let first = staff.into_iter().chain(sees(s, room, thing));
            first.chain(USER.iter().chain([&TAGS]).filter_map(|g| group(s, room, thing, g))).collect()
        }
        Thing::Library(_) => LIBRARY.iter().filter_map(|g| group(s, room, thing, g)).collect(),
        Thing::Area(part) => {
            let area = AREAS.iter().find(|a| a.part == part);
            area.into_iter().flat_map(|a| a.groups).filter_map(|g| group(s, room, thing, g)).collect()
        }
        _ => vec![],
    }
}

fn group(s: &Ui, room: Room, thing: &Thing, (title, fields): &Group) -> Option<El> {
    let lines: Vec<El> = fields.iter().filter_map(|f| line(s, room, thing, f)).collect();
    (!lines.is_empty()).then(|| parts::section(s, tr(title), lines))
}

pub(super) fn line(s: &Ui, room: Room, thing: &Thing, field: &Field) -> Option<El> {
    let t = &s.theme;
    let value = s.office.value(thing, &field.at)?.clone();
    let key = format!("field-{}", field.at);
    let name = tr(&field.name);
    let set = {
        let (thing, at) = (thing.clone(), field.at.to_string());
        move |s: &mut Ui, value: Value| s.office.set(&thing, &at, value)
    };
    let control = match field.kind {
        Flag => {
            let on = value == true;
            row().child(toggle(s, &key, name, on).on_press(move |s: &mut Ui| set(s, json!(!on))))
        }
        Pick(options) => {
            let now = value.as_str().unwrap_or_default();
            let chosen = options.iter().find(|o| o.0.eq_ignore_ascii_case(now)).map_or("?", |o| o.0);
            choices(s, &key, name, options, chosen, move |s, v: &'static str, _| {
                set(s, if v.is_empty() { Value::Null } else { json!(v) });
            })
        }
        Days(options) => choices(s, &key, name, options, value.as_i64().unwrap_or(-1), move |s, v, _| set(s, json!(v))),
        Several(options) => {
            let on: Vec<String> = value.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
            let had = on.clone();
            toggles(s, &key, name, options, &on, move |s, one| set(s, json!(without_or_with(&had, one))))
        }
        kind @ (Words | Secret | Number(..) | Speed | Lines) => {
            let secret = matches!(kind, Secret);
            let now = shown(kind, &value);
            let what = match (now.is_empty(), secret) {
                (true, _) => tr("Not set").to_owned(),
                (_, true) => "••••••".into(),
                _ => now.clone(),
            };
            let faint = now.is_empty();
            let question = (name.to_owned(), tr(field.about).to_owned());
            parts::value(s, &key, name, &what, faint).on_press(move |s: &mut Ui, tx: &mut Tx| {
                let (set, value) = (set.clone(), value.clone());
                let take = move |s: &mut Ui, typed: &str, _: &mut Tx| {
                    set(s, read(kind, typed, &value)?);
                    Ok(())
                };
                if secret {
                    s.ask_secret(question.clone(), tx, take);
                } else {
                    s.ask_for(question.clone(), &now, tx, take);
                }
            })
        }
    };
    let changed = s.office.edits.get(thing).is_some_and(|e| e.iter().any(|e| e.0 == field.at));
    let mark = changed.then(|| text(tr("Changed")).font(font::META).color(t.accent));
    let control = row().gap(12.0).items_center().flex_wrap().child(control).children(mark);
    Some(parts::line(s, room, name, tr(field.about), control))
}

fn without_or_with(had: &[String], one: &str) -> Vec<String> {
    let mut all: Vec<String> = had.iter().filter(|h| *h != one).cloned().collect();
    if all.len() == had.len() {
        all.push(one.to_owned());
    }
    all
}

/// Which libraries a user sees, and up to which age rating.
fn sees(s: &Ui, room: Room, thing: &Thing) -> Option<El> {
    let every = s.office.value(thing, "/EnableAllFolders")? == true;
    let flag = f("/EnableAllFolders", later("All libraries"), later("New ones, too."), Flag);
    let some = (!every).then(|| {
        let shelves = s.office.shelves();
        let names: Vec<(&str, &str)> = shelves.iter().map(|l| (&*l.item_id, &*l.name)).collect();
        let on = s.office.value(thing, "/EnabledFolders").and_then(Value::as_array).into_iter().flatten();
        let on: Vec<String> = on.filter_map(|v| v.as_str().map(str::to_owned)).collect();
        let (had, thing) = (on.clone(), thing.clone());
        let pick = toggles(s, "field-folders", tr("These libraries"), &names, &on, move |s, one| {
            s.office.set(&thing, "/EnabledFolders", json!(without_or_with(&had, one)));
        });
        parts::line(s, room, tr("These libraries"), "", pick)
    });
    let lines = line(s, room, thing, &flag).into_iter().chain(some).chain(ages(s, room, thing));
    Some(parts::section(s, tr("What they can see"), lines))
}

fn ages(s: &Ui, room: Room, thing: &Thing) -> Option<El> {
    let now = s.office.value(thing, "/MaxParentalRating")?.as_i64();
    let Some(jellyvision_core::Seen::Users(_, _, ratings)) = s.office.seen.get(&jellyvision_core::Topic::Users) else {
        return None;
    };
    // Several names can stand for one age.
    let mut known: Vec<(i64, String)> = Vec::new();
    for r in ratings {
        let Some(age) = r.value.map(i64::from) else { continue };
        match known.iter_mut().find(|k| k.0 == age) {
            Some(k) if k.1.len() < 12 => k.1 += &format!(", {}", r.name),
            Some(_) => {}
            None => known.push((age, r.name.clone())),
        }
    }
    known.sort_by_key(|k| k.0);
    let names: Vec<(i64, &str)> =
        [(i64::MAX, tr("Everything"))].into_iter().chain(known.iter().map(|k| (k.0, &*k.1))).collect();
    let thing = thing.clone();
    let pick = choices(s, "field-age", tr("Age rating up to"), &names, now.unwrap_or(i64::MAX), move |s, age, _| {
        let value = if age == i64::MAX { Value::Null } else { json!(age) };
        s.office.set(&thing, "/MaxParentalRating", value);
        // A finer step within the old one means nothing for the new one.
        if s.office.value(&thing, "/MaxParentalSubRating").is_some() {
            s.office.set(&thing, "/MaxParentalSubRating", Value::Null);
        }
    });
    Some(parts::line(s, room, tr("Age rating up to"), "", pick))
}

/// Our name for a kind of library.
pub(super) fn kind_name(kind: Option<&str>) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind.unwrap_or_default()).map_or(later("Library"), |k| k.1)
}

/// Saving, once there is something to save.
pub(super) fn save_bar(s: &Ui, room: Room, thing: &Thing) -> Option<El> {
    let t = &s.theme;
    if !s.office.is_changed(thing) {
        return None;
    }
    let busy = s.office.saving.as_ref() == Some(thing);
    let (saved, dropped) = (thing.clone(), thing.clone());
    let words = if busy { tr("Saving") } else { tr("Not saved yet") };
    let bar = row()
        .key("save-bar")
        .px(18.0)
        .py(11.0)
        .gap(12.0)
        .items_center()
        .radius(30.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(8.0, 28.0, rune::Color::srgb(0).alpha(0.4))
        .child(text(words).font(font::CARD).color(t.soft).mr(8.0))
        .child(button(s, "save", None, tr("Save"), true).on_press(move |s: &mut Ui| s.save(&saved)))
        .child(button(s, "discard", None, tr("Undo changes"), false).on_press(move |s: &mut Ui| {
            s.office.edits.remove(&dropped);
        }));
    let foot = room.bar + if room.narrow() { 88.0 } else { 22.0 };
    Some(
        row()
            .key("save-place")
            .pin(Some(room.rail), None, None, Some(foot))
            .w(room.w - room.rail)
            .justify_center()
            .child(bar),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_become_what_the_server_wants() {
        let port = Number(1.0, 65535.0);
        assert_eq!(read(port, "8096", &json!(1)), Ok(json!(8096)));
        assert!(read(port, "0", &json!(1)).is_err() && read(port, "x", &json!(1)).is_err());
        assert!(read(port, "80.5", &json!(1)).is_err(), "it has none, so it wants none");
        assert_eq!(read(Number(0.5, 3.0), "2", &json!(1.5)), Ok(json!(2.0)));
        assert_eq!(read(Speed, "7,5", &json!(0)), Ok(json!(7_500_000)));
        assert_eq!(read(Lines, " a, b,,", &json!([])), Ok(json!(["a", "b"])));
        assert_eq!((read(Words, "", &Value::Null), read(Words, "", &json!("x"))), (Ok(Value::Null), Ok(json!(""))));
        assert_eq!(shown(Speed, &json!(7_500_000)), "7.5");
    }

    #[test]
    fn a_plugins_settings_get_names() {
        assert_eq!(
            ["MaxCastMembers", "TmdbApiKey", "ServerURL", "enableIt", "UseX265Here"].map(plain),
            ["Max cast members", "Tmdb api key", "Server URL", "enable it", "Use x265 here"]
        );
        let (fields, left) = guessed(&json!({ "ApiKey": "x", "On": true, "Deep": {}, "Names": ["a"] }));
        assert_eq!((fields.len(), left), (3, 1));
    }

    #[test]
    fn no_setting_is_asked_for_twice() {
        for groups in AREAS.iter().map(|a| a.groups).chain([&USER[..], &LIBRARY[..]]) {
            let mut all: Vec<&str> = groups.iter().flat_map(|g| g.1).map(|f| &*f.at).collect();
            let before = all.len();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), before);
        }
    }
}
