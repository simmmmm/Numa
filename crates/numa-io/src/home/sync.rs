use super::{answer, base, curl, escaped, id_text, parsed, words, Failure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub const LINK: &str = "numa-home";

pub const TRASHED: &str = "numa-home-trashed";

pub const RULES: u32 = 4;

pub const ALBUMS: u32 = 1;

pub const CAPTIONS: u32 = 2;

pub const LABELS: u32 = 3;

pub fn rules_after(link: &Link, remote: &[Remote]) -> u32 {
    let said = |what: fn(&Remote) -> bool| remote.iter().any(|photo| photo.deleted.is_none() && what(photo));
    match () {
        _ if said(|photo| photo.time.is_some()) => RULES,
        _ if said(|photo| photo.info.is_some()) => link.rules.max(LABELS),
        _ if said(|photo| photo.caption.is_some()) => link.rules.max(CAPTIONS),
        _ => link.rules.max(ALBUMS),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {

    Down,

    Up,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub address: String,

    pub library: String,
    pub name: String,

    pub since: i64,

    #[serde(default)]
    pub everything: bool,

    #[serde(default)]
    pub keep_here: bool,

    pub photos: BTreeMap<String, Kept>,

    #[serde(default)]
    pub way: Option<Way>,

    #[serde(default)]
    pub gone: BTreeMap<String, Gone>,

    #[serde(default)]
    pub rules: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Gone {

    pub id: String,

    pub here: bool,

    #[serde(default)]
    pub restored: bool,
}

pub fn way(link: &Link, in_home_folder: bool) -> Way {
    link.way.unwrap_or(if in_home_folder { Way::Down } else { Way::Up })
}

pub fn synced(link: &Link, way: Way) -> bool {
    link.keep_here || way == Way::Up
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub id: String,

    pub edits: String,
    pub rating: u8,
    pub flag: String,

    pub updated: i64,

    #[serde(default)]
    pub canon: Option<String>,

    #[serde(default)]
    pub albums: Option<Vec<String>>,

    #[serde(default)]
    pub caption: Option<String>,

    #[serde(default)]
    pub label: Option<String>,

    #[serde(default)]
    pub info: Option<crate::catalog::Info>,

    #[serde(default)]
    pub time: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub path: String,
    pub edits: Option<String>,
    pub rating: u8,
    pub flag: String,

    pub albums: Vec<String>,

    pub changed: i64,

    pub caption: String,
    pub caption_changed: i64,

    pub label: String,

    pub info: crate::catalog::Info,
    pub info_changed: i64,

    pub time: String,
}

impl Local {

    fn edits_agree(&self, kept: &Kept) -> bool {
        digest(self.edits.as_deref()) == kept.edits
            || self
                .edits
                .as_deref()
                .and_then(|edits| {
                    serde_json::to_string(&serde_json::from_str::<numa_core::document::Document>(edits).ok()?).ok()
                })
                .is_some_and(|again| digest(Some(&again)) == kept.edits)
    }

    fn marks_agree(&self, kept: &Kept) -> bool {
        self.rating == kept.rating
            && self.flag == kept.flag
            && kept.label.as_deref().is_none_or(|agreed| agreed == self.label())
            && kept.time.as_deref().is_none_or(|agreed| agreed == self.time())
    }

    pub fn time(&self) -> String {
        time_text(&self.time)
    }

    pub fn label(&self) -> &'static str {
        crate::catalog::Label::from_name(&self.label).name()
    }

    fn info_agrees(&self, kept: &Kept) -> bool {
        kept.info.as_ref().is_none_or(|agreed| *agreed == self.info)
    }

    fn caption_agrees(&self, kept: &Kept) -> bool {
        kept.caption.as_ref().is_none_or(|agreed| *agreed == self.caption)
    }

    fn untouched(&self) -> bool {
        self.edits.is_none()
            && self.rating == 0
            && self.flag == "none"
            && self.label() == "none"
            && self.time().is_empty()
    }

    pub fn kept(&self, id: &str, updated: i64) -> Kept {
        Kept {
            id: id.to_string(),
            edits: digest(self.edits.as_deref()),
            rating: self.rating,
            flag: self.flag.clone(),
            updated,
            canon: Some(canon(self.edits.as_deref())),
            albums: None,
            caption: None,
            label: None,
            info: None,
            time: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Remote {
    #[serde(default, deserialize_with = "id_text")]
    pub id: String,
    #[serde(deserialize_with = "inside_text")]
    pub path: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime: i64,
    #[serde(default)]
    pub taken: Option<i64>,
    #[serde(default)]
    pub rating: u8,
    #[serde(default = "no_flag")]
    pub flag: String,

    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub updated: i64,

    #[serde(default)]
    pub albums: Option<Vec<String>>,

    #[serde(default)]
    pub caption: Option<String>,

    #[serde(default)]
    pub label: Option<String>,

    #[serde(default)]
    pub info: Option<crate::catalog::Info>,

    #[serde(default)]
    pub time: Option<String>,

    #[serde(default)]
    pub deleted: Option<i64>,
}

impl Remote {

    pub fn at_home(&self) -> crate::catalog::AtHome {
        crate::catalog::AtHome {
            path: self.path.clone(),
            id: self.id.clone(),
            size: self.size,
            mtime: self.mtime,
            taken: self.taken,
            rating: self.rating,
            flag: flag(&self.flag),
            caption: self.caption.clone().unwrap_or_default(),
            label: crate::catalog::Label::from_name(self.label.as_deref().unwrap_or_default()),
            info: self.info.as_ref().map(crate::catalog::Info::tidy).unwrap_or_default(),
            time: self.time.as_deref().and_then(crate::catalog::SetTime::parse),
        }
    }

    pub fn kept(&self) -> Kept {
        let flag = flag_name(flag(&self.flag)).to_string();
        Kept {
            id: self.id.clone(),
            edits: digest(None),
            rating: self.rating.min(5),
            flag,
            updated: self.updated,
            canon: (!self.edited).then(String::new),
            albums: self.albums.clone(),
            caption: self.caption.as_deref().map(crate::catalog::tidy_caption),
            label: self.label.as_deref().map(|label| crate::catalog::Label::from_name(label).name().to_string()),
            info: self.info.as_ref().map(crate::catalog::Info::tidy),
            time: self.time.as_deref().map(time_text),
        }
    }
}

pub fn time_text(text: &str) -> String {
    crate::catalog::SetTime::text(crate::catalog::SetTime::parse(text).as_ref())
}

fn no_flag() -> String {
    "none".to_string()
}

pub fn digest(edits: Option<&str>) -> String {
    edits.map_or_else(String::new, |edits| crate::offload::hex(twox_hash::XxHash3_128::oneshot(edits.as_bytes())))
}

pub fn canon(edits: Option<&str>) -> String {
    let Some(edits) = edits else { return String::new() };
    match serde_json::from_str::<numa_core::document::Document>(edits) {
        Ok(mut document) => {
            document.source.path.clear();
            document.moment = None;
            match document.is_untouched() {
                true => String::new(),
                false => digest(serde_json::to_string(&document).ok().as_deref()),
            }
        }
        Err(_) => digest(Some(edits)),
    }
}

pub fn flag_name(flag: crate::catalog::Flag) -> &'static str {
    match flag {
        crate::catalog::Flag::Picked => "pick",
        crate::catalog::Flag::Rejected => "reject",
        crate::catalog::Flag::None => "none",
    }
}

pub fn flag(name: &str) -> crate::catalog::Flag {
    match name {
        "pick" => crate::catalog::Flag::Picked,
        "reject" => crate::catalog::Flag::Rejected,
        _ => crate::catalog::Flag::None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Parts {
    pub edits: bool,
    pub marks: bool,

    pub albums: bool,

    pub caption: bool,

    pub info: bool,
}

impl Parts {
    pub const ALL: Parts = Parts { edits: true, marks: true, albums: false, caption: false, info: false };

    pub fn any(self) -> bool {
        self.edits || self.marks || self.albums || self.caption || self.info
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {

    Arrive(Remote),

    Both {
        path: String,
        id: String,
        theirs: Option<Remote>,
        down: Parts,
        up: Parts,
        albums: Option<Vec<String>>,
        caption: Option<String>,
        info: Option<crate::catalog::Info>,
    },

    Send(String),

    Trash { path: String, id: String },

    Delete { path: String, id: String },

    PutBack(Remote),

    Restore(String),
}

pub fn albums(agreed: Option<&[String]>, ours: &[String], theirs: &[String]) -> Vec<String> {
    let key = |name: &String| name.to_lowercase();
    let set = |names: &[String]| names.iter().map(key).collect::<HashSet<String>>();
    let (o, t) = (set(ours), set(theirs));
    let agreed = agreed.map(set);
    let mut merged: BTreeMap<String, String> = BTreeMap::new();
    for name in ours.iter().chain(theirs) {
        let at = key(name);
        let keep = match &agreed {
            None => true,
            Some(agreed) => (o.contains(&at) && t.contains(&at)) || !agreed.contains(&at),
        };
        if keep {
            merged.entry(at).or_insert_with(|| name.clone());
        }
    }
    merged.into_values().collect()
}

pub fn same_albums(a: &[String], b: &[String]) -> bool {
    let set = |names: &[String]| names.iter().map(|name| name.to_lowercase()).collect::<HashSet<String>>();
    set(a) == set(b)
}

pub fn caption(agreed: Option<&str>, ours: &str, theirs: &str, theirs_later: bool) -> String {
    keep_both(agreed, ours, theirs, theirs_later, crate::catalog::CAPTION_LIMIT)
}

pub fn keep_both(agreed: Option<&str>, ours: &str, theirs: &str, theirs_later: bool, limit: usize) -> String {
    let (first, second) = match theirs_later {
        true => (theirs, ours),
        false => (ours, theirs),
    };
    match agreed {
        _ if ours == theirs => ours.to_string(),
        Some(agreed) if agreed == ours => theirs.to_string(),
        Some(agreed) if agreed == theirs => ours.to_string(),
        _ if first.contains(second) => first.to_string(),
        _ if second.contains(first) => second.to_string(),
        _ => Some(format!("{first}\n\n{second}"))
            .filter(|both| both.chars().count() <= limit)
            .unwrap_or_else(|| first.to_string()),
    }
}

pub fn info(
    agreed: Option<&crate::catalog::Info>,
    ours: &crate::catalog::Info,
    theirs: &crate::catalog::Info,
    theirs_later: bool,
) -> crate::catalog::Info {
    let (later, earlier) = match theirs_later {
        true => (theirs, ours),
        false => (ours, theirs),
    };
    let word = |later: &str, earlier: &str| if later.is_empty() { earlier } else { later }.to_string();
    match agreed {
        _ if ours == theirs => ours.clone(),
        Some(agreed) if agreed == ours => theirs.clone(),
        Some(agreed) if agreed == theirs => ours.clone(),
        _ if ours.is_empty() => theirs.clone(),
        _ if theirs.is_empty() => ours.clone(),
        _ => crate::catalog::Info {
            title: word(&later.title, &earlier.title),
            copyright: word(&later.copyright, &earlier.copyright),
            location: word(&later.location, &earlier.location),
            keywords: later.keywords.clone(),
        }
        .with_keywords(&earlier.keywords),
    }
}

fn infos(
    kept: Option<&Kept>,
    ours: &Local,
    theirs: Option<&Remote>,
) -> Option<(crate::catalog::Info, crate::catalog::Info)> {
    let agreed = kept.and_then(|kept| kept.info.as_ref());
    let home =
        theirs.and_then(|theirs| theirs.info.as_ref()).map(crate::catalog::Info::tidy).or_else(|| agreed.cloned())?;
    let theirs_later = theirs.is_some_and(|theirs| ours.info_changed > 0 && theirs.updated > ours.info_changed);
    Some((info(agreed, &ours.info, &home, theirs_later), home))
}

fn first_label(kept: &Kept, ours: &Local, theirs: Option<&Remote>) -> (bool, bool) {
    let label = match (kept.label.as_deref(), theirs.and_then(|theirs| theirs.label.as_deref())) {
        (None, Some(home)) if home != ours.label() => (ours.label() == "none", ours.label() != "none"),
        _ => (false, false),
    };

    let time = match (kept.time.as_deref(), theirs.and_then(|theirs| theirs.time.as_deref()).map(time_text)) {
        (None, Some(home)) if home != ours.time() => (ours.time().is_empty(), !ours.time().is_empty()),
        _ => (false, false),
    };
    (label.0 || time.0, label.1 || time.1)
}

pub fn time_up(kept: Option<&Kept>, ours: &Local, theirs: Option<&Remote>) -> String {
    let unagreed = kept.is_none_or(|kept| kept.time.is_none());
    match theirs.and_then(|theirs| theirs.time.as_deref()).map(time_text) {
        Some(home) if unagreed && ours.time().is_empty() => home,
        _ => ours.time(),
    }
}

pub fn time_down(kept: Option<&Kept>, ours: &Local, theirs: &Remote) -> Option<Option<crate::catalog::SetTime>> {
    let unagreed = kept.is_none_or(|kept| kept.time.is_none());
    let home = time_text(theirs.time.as_deref()?);
    (!(unagreed && home.is_empty() && !ours.time().is_empty())).then(|| crate::catalog::SetTime::parse(&home))
}

pub fn label_up(kept: Option<&Kept>, ours: &Local, theirs: Option<&Remote>) -> String {
    let unagreed = kept.is_none_or(|kept| kept.label.is_none());
    match theirs.and_then(|theirs| theirs.label.as_deref()) {
        Some(home) if unagreed && ours.label() == "none" => crate::catalog::Label::from_name(home).name().to_string(),
        _ => ours.label().to_string(),
    }
}

pub fn label_down(kept: Option<&Kept>, ours: &Local, theirs: &Remote) -> Option<crate::catalog::Label> {
    let unagreed = kept.is_none_or(|kept| kept.label.is_none());
    let home = crate::catalog::Label::from_name(theirs.label.as_deref()?);
    (!(unagreed && home == crate::catalog::Label::None && ours.label() != "none")).then_some(home)
}

fn captions(kept: Option<&Kept>, ours: &Local, theirs: Option<&Remote>) -> Option<(String, String)> {
    let agreed = kept.and_then(|kept| kept.caption.as_deref());
    let home = theirs
        .and_then(|theirs| theirs.caption.as_deref())
        .map(crate::catalog::tidy_caption)
        .or_else(|| agreed.map(str::to_string))?;

    let theirs_later = theirs.is_some_and(|theirs| ours.caption_changed > 0 && theirs.updated > ours.caption_changed);
    Some((caption(agreed, &ours.caption, &home, theirs_later), home))
}

pub fn plan(link: &Link, remote: &[Remote], local: &[Local], trashed: &BTreeMap<String, i64>) -> Vec<Step> {
    let here: HashMap<&str, &Local> = local.iter().map(|photo| (photo.path.as_str(), photo)).collect();

    let paired: HashMap<&str, &str> =
        link.photos.iter().map(|(path, kept)| (kept.id.as_str(), path.as_str())).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut steps = Vec::new();
    for theirs in remote {
        let kept = match link.photos.get_key_value(theirs.path.as_str()) {
            Some((path, kept)) if theirs.id.is_empty() || kept.id == theirs.id => Some((path.as_str(), kept)),
            _ => paired
                .get(theirs.id.as_str())
                .and_then(|path| link.photos.get_key_value(*path))
                .map(|(path, kept)| (path.as_str(), kept)),
        };
        let step = match (kept, theirs.deleted) {

            (None, Some(_)) => None,
            (Some((path, kept)), Some(_)) => {
                seen.insert(path);
                match here.get(path) {

                    Some(ours)
                        if !ours.edits_agree(kept)
                            || !ours.marks_agree(kept)
                            || !ours.caption_agrees(kept)
                            || !ours.info_agrees(kept) =>
                    {
                        Some(Step::Restore(path.to_string()))
                    }
                    _ => Some(Step::Trash { path: path.to_string(), id: kept.id.clone() }),
                }
            }
            (Some((path, kept)), None) => {
                seen.insert(path);
                match here.get(path) {
                    Some(ours) => both(path, kept, ours, Some(theirs)),

                    None if trashed.contains_key(path) && theirs.updated > kept.updated => {
                        Some(Step::PutBack(Remote { path: path.to_string(), ..theirs.clone() }))
                    }
                    None if trashed.contains_key(path) => {
                        Some(Step::Delete { path: path.to_string(), id: kept.id.clone() })
                    }

                    None => None,
                }
            }
            (None, None) => {
                seen.insert(&theirs.path);
                match (here.get(theirs.path.as_str()), link.gone.contains_key(&theirs.path)) {

                    (Some(ours), _) => fresh(ours, theirs),

                    (None, true) => Some(Step::PutBack(theirs.clone())),
                    (None, false) => Some(Step::Arrive(theirs.clone())),
                }
            }
        };
        steps.extend(step);
    }
    for ours in local.iter().filter(|ours| !seen.contains(ours.path.as_str())) {
        let step = match link.photos.get(&ours.path) {
            Some(kept) => both(&ours.path, kept, ours, None),

            None => match link.gone.get(&ours.path) {
                Some(gone) if gone.restored => None,
                Some(_) => Some(Step::Restore(ours.path.clone())),
                None => Some(Step::Send(ours.path.clone())),
            },
        };
        steps.extend(step);
    }
    let gone_here = link.photos.iter().filter(|(path, _)| {
        !seen.contains(path.as_str()) && !here.contains_key(path.as_str()) && trashed.contains_key(*path)
    });
    steps.extend(gone_here.map(|(path, kept)| Step::Delete { path: path.clone(), id: kept.id.clone() }));
    steps
}

fn both(path: &str, kept: &Kept, ours: &Local, theirs: Option<&Remote>) -> Option<Step> {
    let changed = theirs.filter(|theirs| theirs.updated > kept.updated);
    let relabelled = changed
        .and_then(|theirs| theirs.label.as_deref())
        .is_some_and(|label| kept.label.as_deref().is_some_and(|agreed| agreed != label));
    let retimed = changed
        .and_then(|theirs| theirs.time.as_deref())
        .is_some_and(|time| kept.time.as_deref().is_some_and(|agreed| agreed != time_text(time)));
    let marked =
        changed.is_some_and(|theirs| theirs.rating != kept.rating || theirs.flag != kept.flag) || relabelled || retimed;
    let marks_here = !ours.marks_agree(kept);

    let theirs_later = changed.is_some_and(|theirs| ours.changed > 0 && theirs.updated > ours.changed);
    let (down_marks, up_marks) = match (marked, marks_here) {
        (true, true) if theirs_later => (true, false),
        (true, true) => (false, true),
        (false, false) => first_label(kept, ours, theirs),
        (marked, here) => (marked, here),
    };
    let theirs_albums = theirs.and_then(|theirs| theirs.albums.as_deref()).or(kept.albums.as_deref());
    let albums = theirs_albums
        .map(|theirs_albums| (self::albums(kept.albums.as_deref(), &ours.albums, theirs_albums), theirs_albums));
    let caption = captions(Some(kept), ours, theirs);
    let info = infos(Some(kept), ours, theirs);
    let down = Parts {

        edits: changed.is_some(),
        marks: down_marks,
        albums: albums.as_ref().is_some_and(|(merged, _)| !same_albums(merged, &ours.albums)),
        caption: caption.as_ref().is_some_and(|(merged, _)| *merged != ours.caption),
        info: info.as_ref().is_some_and(|(merged, _)| *merged != ours.info),
    };
    let up = Parts {
        edits: !ours.edits_agree(kept),
        marks: up_marks,
        albums: albums.as_ref().is_some_and(|(merged, theirs)| !same_albums(merged, theirs)),
        caption: caption.as_ref().is_some_and(|(merged, theirs)| merged != theirs),
        info: info.as_ref().is_some_and(|(merged, theirs)| merged != theirs),
    };
    let albums = albums.map(|(merged, _)| merged);
    let caption = caption.map(|(merged, _)| merged);
    let info = info.map(|(merged, _)| merged);

    let said_label = (kept.label.is_none() && theirs.is_some_and(|theirs| theirs.label.is_some()))
        || (kept.time.is_none() && theirs.is_some_and(|theirs| theirs.time.is_some()));
    let first = (kept.albums.is_none() && albums.is_some())
        || (kept.caption.is_none() && caption.is_some())
        || (kept.info.is_none() && info.is_some())
        || said_label;
    (down.any() || up.any() || first).then(|| Step::Both {
        path: path.to_string(),
        id: kept.id.clone(),
        theirs: theirs.cloned(),
        down,
        up,
        albums,
        caption,
        info,
    })
}

fn fresh(ours: &Local, theirs: &Remote) -> Option<Step> {
    let albums =
        theirs.albums.as_deref().map(|theirs_albums| (albums(None, &ours.albums, theirs_albums), theirs_albums));
    let moved = |merged: &[String], side: &[String]| !same_albums(merged, side);
    let (mut down, mut up) = match ours.untouched() {
        true => (Parts::ALL, Parts::default()),
        false => (Parts::default(), Parts::ALL),
    };

    down.edits = true;
    down.albums = albums.as_ref().is_some_and(|(merged, _)| moved(merged, &ours.albums));
    up.albums = albums.as_ref().is_some_and(|(merged, theirs)| moved(merged, theirs));
    let caption = captions(None, ours, Some(theirs));
    down.caption = caption.as_ref().is_some_and(|(merged, _)| *merged != ours.caption);
    up.caption = caption.as_ref().is_some_and(|(merged, theirs)| merged != theirs);
    let info = infos(None, ours, Some(theirs));
    down.info = info.as_ref().is_some_and(|(merged, _)| *merged != ours.info);
    up.info = info.as_ref().is_some_and(|(merged, theirs)| merged != theirs);
    let (albums, caption, info) =
        (albums.map(|(merged, _)| merged), caption.map(|(merged, _)| merged), info.map(|(merged, _)| merged));
    Some(Step::Both {
        path: ours.path.clone(),
        id: theirs.id.clone(),
        theirs: Some(theirs.clone()),
        down,
        up,
        albums,
        caption,
        info,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Settled {

    Same,

    Up,

    Down,

    UpKeepingTheirs,

    DownKeepingOurs,
}

pub fn settle(kept: &Kept, ours: &Local, theirs: Option<&str>, theirs_updated: i64) -> Settled {
    let home = canon(theirs);
    if home == canon(ours.edits.as_deref()) {
        return Settled::Same;
    }

    let theirs_changed = kept.canon.as_ref().is_none_or(|agreed| *agreed != home);
    match (!ours.edits_agree(kept), theirs_changed) {
        (false, _) => Settled::Down,
        (true, false) => Settled::Up,
        (true, true) if ours.changed > 0 && theirs_updated > ours.changed => Settled::DownKeepingOurs,
        (true, true) => Settled::UpKeepingTheirs,
    }
}

pub fn settle_new(ours: &Local, theirs: Option<&str>, theirs_updated: i64) -> Settled {
    match canon(theirs).is_empty() && !canon(ours.edits.as_deref()).is_empty() {
        true => Settled::Up,
        false => settle(&Kept::default(), ours, theirs, theirs_updated),
    }
}

pub const KEEP_EVERY: usize = 25;

pub fn keep_now(steps_done: usize) -> bool {
    steps_done > 0 && steps_done.is_multiple_of(KEEP_EVERY)
}

pub fn aside(from_home: bool, when: &str, device: &str) -> String {
    match from_home {
        true => format!("From Numa Home, {when}"),
        false => format!("From {device}"),
    }
}

pub fn device_label(account: &str, device: &str) -> String {
    match device.trim() {
        "" => format!("{account}'s device"),
        device if device.to_lowercase().contains(&account.to_lowercase()) => device.to_string(),
        device => format!("{account}'s {device}"),
    }
}

pub fn listed_after(link: &Link) -> i64 {
    match link.everything && link.rules >= ALBUMS {
        true => link.since,
        false => 0,
    }
}

pub fn next_since(since: i64, remote: &[Remote]) -> i64 {
    remote.iter().map(|photo| photo.updated).fold(since, i64::max)
}

pub fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = Path::new(relative);
    let plain = relative.components().all(|part| matches!(part, Component::Normal(_)));
    (plain && relative.components().next().is_some()).then(|| root.join(relative))
}

fn inside_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let path = String::deserialize(from)?;
    match inside(Path::new(""), &path) {
        Some(_) => Ok(path),
        None => Err(serde::de::Error::custom("a path outside the folder")),
    }
}

pub fn folder_name(name: &str) -> String {
    let plain = name.replace('/', "-").trim().to_string();
    match plain.is_empty() || plain.starts_with('.') {
        true => format!("Folder {plain}"),
        false => plain,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Month {

    pub key: String,

    pub name: String,
    pub count: usize,
    pub bytes: u64,
}

pub fn month_of(photo: &Remote) -> String {
    let (year, month, _) = crate::import::civil(photo.taken.unwrap_or(photo.mtime));
    format!("{year}-{month:02}")
}

pub fn months(photos: &[Remote]) -> Vec<Month> {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut months: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for photo in photos {
        let month = months.entry(month_of(photo)).or_default();
        month.0 += 1;
        month.1 += photo.size;
    }
    months
        .into_iter()
        .rev()
        .map(|(key, (count, bytes))| {
            let (year, month) = key.split_once('-').unwrap_or_default();
            let name =
                format!("{} {year}", NAMES.get(month.parse::<usize>().unwrap_or(1).saturating_sub(1)).unwrap_or(&""));
            Month { key, name, count, bytes }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Library {
    #[serde(deserialize_with = "id_text")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub count: u64,
}

fn get(address: &str, path: &str) -> Vec<OsString> {
    curl(words(&["--max-time", "120", "--header", "@-"]), format!("{}/api/v1/{path}", base(address)))
}

pub fn list_libraries(address: &str) -> Vec<OsString> {
    get(address, "libraries")
}

pub fn libraries(out: &str) -> Result<Vec<Library>, Failure> {
    parsed(answer(out)?)
}

pub fn new_library(address: &str, name: &str) -> Vec<OsString> {
    let body = serde_json::json!({ "name": name }).to_string();
    let rest = [
        "--max-time",
        "30",
        "--request",
        "POST",
        "--header",
        "@-",
        "--header",
        "Content-Type: application/json",
        "--data-binary",
        &body,
    ];
    curl(words(&rest), format!("{}/api/v1/libraries", base(address)))
}

pub fn made_library(out: &str) -> Result<Library, Failure> {
    parsed(answer(out)?)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pace {

    pub night: bool,

    pub unmetered: bool,
}

impl Default for Pace {
    fn default() -> Self {
        Self { night: true, unmetered: true }
    }
}

impl Pace {
    pub const NIGHT: std::ops::Range<i32> = 1..6;

    pub fn allows(self, hour: i32, metered: bool) -> bool {
        (!self.night || Self::NIGHT.contains(&hour)) && !(self.unmetered && metered)
    }
}

pub fn get_photo(address: &str, id: &str) -> Vec<OsString> {
    get(address, &format!("photos/{}", escaped(id)))
}

pub fn library_of(out: &str) -> Result<String, Failure> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(deserialize_with = "id_text")]
        library: String,
    }
    Ok(parsed::<Answer>(answer(out)?)?.library)
}

pub fn list_photos(address: &str, library: &str, since: i64) -> Vec<OsString> {
    get(address, &format!("libraries/{}/photos?since={since}", escaped(library)))
}

pub fn list_changes(address: &str, library: &str, since: i64, synced: bool, rules: u32) -> Vec<OsString> {
    let synced = if synced { "&synced=1" } else { "" };
    get(address, &format!("libraries/{}/photos?since={since}&gone=1&rules={rules}{synced}", escaped(library)))
}

fn post(address: &str, path: &str, body: &serde_json::Value) -> Vec<OsString> {
    let body = body.to_string();
    let rest = [
        "--max-time",
        "120",
        "--request",
        "POST",
        "--header",
        "@-",
        "--header",
        "Content-Type: application/json",
        "--data-binary",
        &body,
    ];
    curl(words(&rest), format!("{}/api/v1/{path}", base(address)))
}

pub fn album_call(address: &str, call: &super::album_sync::Call) -> Vec<OsString> {

    let most = if call.file.is_some() { "3600" } else { "120" };
    let mut rest = vec!["--max-time", most, "--request", call.method, "--header", "@-"];
    if let Some(body) = &call.body {
        rest.extend(["--header", "Content-Type: application/json", "--data-binary", body.as_str()]);
    }
    let file = call.file.iter().flat_map(|file| [OsString::from("--upload-file"), file.into()]);
    curl(words(&rest).into_iter().chain(file), format!("{}/api/v1/{}", base(address), call.path))
}

pub fn status_and_body(out: &str) -> (u16, String) {
    match out.rsplit_once('\n') {
        Some((body, status)) => (status.trim().parse().unwrap_or(0), body.to_string()),
        None => (out.trim().parse().unwrap_or(0), String::new()),
    }
}

fn numbers(ids: &[String]) -> Vec<i64> {
    ids.iter().filter_map(|id| id.parse().ok()).collect()
}

pub fn delete_photos(address: &str, ids: &[String]) -> Vec<OsString> {
    post(address, "photos/delete", &serde_json::json!({ "ids": numbers(ids) }))
}

pub fn move_photos(address: &str, ids: &[String], library: &str) -> Vec<OsString> {
    post(
        address,
        "photos/move",
        &serde_json::json!({ "ids": numbers(ids), "library": library.parse::<i64>().unwrap_or(0) }),
    )
}

pub fn moved(out: &str) -> Result<u64, Failure> {
    let answer: serde_json::Value = parsed(answer(out)?)?;
    Ok(answer["moved"].as_u64().unwrap_or(0))
}

pub fn restore(address: &str, library: &str, paths: &[String]) -> Vec<OsString> {
    post(address, &format!("libraries/{}/restore", escaped(library)), &serde_json::json!({ "paths": paths }))
}

pub fn restored(out: &str) -> Result<Vec<(String, String)>, Failure> {
    #[derive(Deserialize)]
    struct Back {
        #[serde(deserialize_with = "id_text")]
        id: String,
        path: String,
    }
    #[derive(Deserialize)]
    struct Answer {
        photos: Vec<Back>,
    }
    Ok(parsed::<Answer>(answer(out)?)?.photos.into_iter().map(|back| (back.id, back.path)).collect())
}

pub fn put_in_album(address: &str, ids: &[String], album: Result<&str, &str>, inside: bool) -> Vec<OsString> {
    let body = match album {
        Ok(key) => serde_json::json!({ "ids": numbers(ids), "album": key, "inside": inside }),
        Err(name) => serde_json::json!({ "ids": numbers(ids), "name": name, "inside": inside }),
    };
    post(address, "photos/album", &body)
}

pub fn album_key(out: &str) -> Result<String, Failure> {
    #[derive(Deserialize)]
    struct Answer {
        album: String,
    }
    Ok(parsed::<Answer>(answer(out)?)?.album)
}

pub fn list_albums(address: &str) -> Vec<OsString> {
    get(address, "albums")
}

pub fn albums_at_home(out: &str) -> Result<Vec<(String, String)>, Failure> {
    #[derive(Deserialize)]
    struct Album {
        key: String,
        name: String,
    }
    Ok(parsed::<Vec<Album>>(answer(out)?)?.into_iter().map(|album| (album.key, album.name)).collect())
}

pub fn hash_photos(address: &str, ids: &[String]) -> Vec<OsString> {
    post(address, "photos/hashes", &serde_json::json!({ "ids": numbers(ids) }))
}

pub fn photo_hashes(out: &str) -> Result<HashMap<String, String>, Failure> {
    #[derive(Deserialize)]
    struct Hashed {
        #[serde(deserialize_with = "id_text")]
        id: String,
        hash: String,
    }
    Ok(parsed::<Vec<Hashed>>(answer(out)?)?.into_iter().map(|one| (one.id, one.hash)).collect())
}

pub fn short_of_room(free: u64, total: u64) -> bool {
    free < (total / 10).max(20 * 1_000_000_000)
}

pub fn old_folders(folders: Vec<PathBuf>, kept: &[PathBuf]) -> Vec<PathBuf> {
    folders.into_iter().filter(|folder| !kept.contains(folder)).collect()
}

pub fn stop_syncing(address: &str, library: &str) -> Vec<OsString> {
    let rest = ["--max-time", "30", "--request", "DELETE", "--header", "@-"];
    curl(words(&rest), format!("{}/api/v1/libraries/{}/sync", base(address), escaped(library)))
}

pub fn delete_library(address: &str, library: &str) -> Vec<OsString> {
    post(address, "libraries/delete", &serde_json::json!({ "ids": numbers(&[library.to_string()]) }))
}

pub fn photos(out: &str) -> Result<Vec<Remote>, Failure> {
    parsed(answer(out)?)
}

pub fn original(address: &str, id: &str, to: &Path) -> Vec<OsString> {
    let rest = words(&["--header", "@-", "--output"]).into_iter().chain([to.into()]);
    curl(rest, format!("{}/api/v1/photos/{}/original", base(address), escaped(id)))
}

pub fn thumbnails(address: &str, wanted: &[(String, PathBuf)]) -> Vec<OsString> {
    let start = [
        "curl",
        "--silent",
        "--show-error",
        "--fail",
        "--parallel",
        "--parallel-max",
        "8",
        "--connect-timeout",
        "10",
        "--max-time",
        "600",
        "--header",
        "@-",
        "--write-out",
        "%{http_code} %{filename_effective}\n",
    ];
    let each = wanted.iter().flat_map(|(id, to)| {
        ["--output".into(), to.into(), format!("{}/api/v1/photos/{}/thumb?edge=256", base(address), escaped(id)).into()]
    });
    words(&start).into_iter().chain(each).collect()
}

pub fn thumbnails_came(out: &str) -> Result<HashSet<PathBuf>, Failure> {
    let statuses: Vec<(u16, &str)> = out
        .lines()
        .map(|line| {
            let (status, file) = line.split_once(' ').unwrap_or((line, ""));
            (status.trim().parse().unwrap_or(0), file)
        })
        .collect();
    if statuses.iter().any(|(status, _)| *status == 401) {
        return Err(Failure::SignIn("Sign in again".to_string()));
    }
    if statuses.iter().all(|(status, _)| *status == 0) {
        return Err(Failure::Unreachable);
    }
    Ok(statuses.into_iter().filter(|(status, _)| *status == 200).map(|(_, file)| PathBuf::from(file)).collect())
}

pub fn preview(address: &str, id: &str, to: &Path) -> Vec<OsString> {
    let rest = words(&["--fail", "--max-time", "120", "--header", "@-", "--output"]).into_iter().chain([to.into()]);
    curl(rest, format!("{}/api/v1/photos/{}/preview", base(address), escaped(id)))
}

pub fn get_edits(address: &str, id: &str) -> Vec<OsString> {
    get(address, &format!("photos/{}/edits", escaped(id)))
}

pub fn edits(out: &str) -> Result<(Option<String>, i64), Failure> {
    #[derive(Deserialize)]
    struct Answer {
        edits: Option<serde_json::Value>,
        #[serde(default)]
        updated: i64,
    }
    let answer: Answer = parsed(answer(out)?)?;
    let stack = answer.edits.and_then(|edits| match edits {
        serde_json::Value::String(text) if text.is_empty() => None,
        serde_json::Value::String(text) => Some(text),
        serde_json::Value::Null => None,
        other => Some(other.to_string()),
    });
    Ok((stack, answer.updated))
}

pub fn put_marks(address: &str, id: &str, rating: u8, flag: &str, label: &str, time: &str) -> Vec<OsString> {
    let body = serde_json::json!({ "rating": rating, "flag": flag, "label": label, "time": time }).to_string();
    let rest =
        ["--request", "PUT", "--header", "@-", "--header", "Content-Type: application/json", "--data-binary", &body];
    curl(words(&rest), format!("{}/api/v1/photos/{}/marks", base(address), escaped(id)))
}

pub fn put_caption(address: &str, id: &str, caption: &str) -> Vec<OsString> {
    let body = serde_json::json!({ "caption": caption }).to_string();
    let rest =
        ["--request", "PUT", "--header", "@-", "--header", "Content-Type: application/json", "--data-binary", &body];
    curl(words(&rest), format!("{}/api/v1/photos/{}/caption", base(address), escaped(id)))
}

pub fn put_info(address: &str, id: &str, info: &crate::catalog::Info) -> Vec<OsString> {
    let body = serde_json::to_string(info).unwrap_or_default();
    let rest =
        ["--request", "PUT", "--header", "@-", "--header", "Content-Type: application/json", "--data-binary", &body];
    curl(words(&rest), format!("{}/api/v1/photos/{}/info", base(address), escaped(id)))
}

pub fn caption_put(out: &str) -> Result<Option<i64>, Failure> {
    match out.rsplit_once('\n').map_or(out, |(_, status)| status).trim() {
        "404" | "405" => Ok(None),
        _ => updated(out).map(Some),
    }
}

pub fn edits_put(out: &str) -> Result<(i64, bool), Failure> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        updated: i64,
        #[serde(default)]
        conflict: bool,
    }
    parsed::<Answer>(answer(out)?).map_or(Ok((0, false)), |answer| Ok((answer.updated, answer.conflict)))
}

pub fn updated(out: &str) -> Result<i64, Failure> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        updated: i64,
    }
    Ok(parsed::<Answer>(answer(out)?).map_or(0, |answer| answer.updated))
}

#[cfg(test)]
mod tests;
