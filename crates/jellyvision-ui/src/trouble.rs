//! What goes wrong, in words.

use crate::lang::{tr, trf};
use jellyvision_core::Trouble;
use jellyvision_core::api::ApiError;
use jellyvision_player::PlayerError;

/// Why the server didn't do it, in words for whoever asked.
pub(crate) fn reason(e: &ApiError) -> String {
    match e {
        ApiError::Offline => tr("The server can't be reached.").into(),
        ApiError::Unauthorized | ApiError::Status(401 | 403) => {
            tr("The server doesn't let this account do that.").into()
        }
        ApiError::Status(400) => tr("The server didn't accept that.").into(),
        ApiError::Status(404) => tr("The server no longer has it.").into(),
        ApiError::Status(code) => trf!("The server answered with an error ({code}).", code = code),
        ApiError::Decode(_) => {
            tr("The server's answer couldn't be read. It may be too old, or newer than JellyVision.").into()
        }
        ApiError::BadUrl => tr("That isn't a valid address.").into(),
    }
}

pub(crate) fn words(what: &Trouble) -> String {
    match what {
        Trouble::Server(e) => reason(e),
        Trouble::Here(why) => trf!("Something on this computer doesn't work: {why}", why = why),
        Trouble::Settings(why) => trf!("Your settings couldn't be saved: {why}", why = why),
        Trouble::Remote(e) => trf!("The other device didn't get that. {why}", why = reason(e)),
        Trouble::MayNotRecord => tr("Your account isn't allowed to change what gets recorded.").into(),
        Trouble::Recording(e) => trf!("That couldn't be changed. {why}", why = reason(e)),
        Trouble::Adding(name, e) => trf!("Nothing was added to {name}. {why}", name = name, why = reason(e)),
        Trouble::Playlist(e) => trf!("The playlist couldn't be changed. {why}", why = reason(e)),
        Trouble::MayNotStartGroups => tr("Your account isn't allowed to start groups.").into(),
        Trouble::MayNotJoinGroups => tr("Your account isn't allowed to join groups.").into(),
        Trouble::Group(e) => trf!("The group didn't get that. {why}", why = reason(e)),
    }
}

/// Why there is no playback at all.
pub(crate) fn no_player(e: &PlayerError) -> String {
    match e {
        PlayerError::NotInstalled => {
            tr("libmpv wasn't found. Install mpv, or put its library next to JellyVision.").into()
        }
        PlayerError::TooOld => tr("This libmpv is too old").into(),
        PlayerError::Failed(why) => trf!("Video playback couldn't start: {why}", why = why),
    }
}
