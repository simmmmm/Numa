#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Client {
    Linux,
    Mac,
    Ipad,
    Iphone,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {

    NoFolders,
    Albums,

    PeopleNoModel,

    People,

    HomeNotSetUp,

    HomeNoFolders,
    Places,

    Today,

    Album,

    TripNoDays,

    NoPhotos,

    NoMatches,

    StillReading,

    TidyUp,

    TidyUpHere,

    TidyUpKind,

    NothingToAdd,

    NothingToAddToDay,

    NoCameras,

    HomeFailed,

    CannotPlay,

    CannotPlayLive,

    CouldNotOpen,

    NoCameraData,

    NoPresets,

    NoLuts,

    GettingMap,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    AddFolder,
    ImportFromCard,
    NewAlbum,
    DownloadFaceModel,
    HidePeople,
    SetUpHome,
    LookAgain,

    AddTrack,

    Import,
    TryAgain,

    AddDays,
}

#[derive(Clone, Copy, Debug)]
pub struct Button {
    pub label: &'static str,
    pub action: Action,
}

#[derive(Clone, Copy, Debug)]
pub struct Symbol {
    pub gnome: &'static str,
    pub sf: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Empty {
    pub symbol: Symbol,
    pub title: &'static str,
    pub text: &'static str,
    pub buttons: &'static [Button],
}

const fn symbol(gnome: &'static str, sf: &'static str) -> Symbol {
    Symbol { gnome, sf }
}

pub fn empty(page: Page) -> Empty {
    EMPTIES.iter().find(|(each, _)| *each == page).map(|(_, empty)| *empty).expect("every page is in EMPTIES")
}

const EMPTIES: [(Page, Empty); 27] = [
    (Page::NoFolders, Empty {
        symbol: symbol("mark", "mark"),
        title: "No Folders Yet",
        text: "Add a folder of photos to start. Numa never moves or changes them.",
        buttons: &[Button { label: "Add Folder", action: Action::AddFolder }, Button { label: "Import from Card", action: Action::ImportFromCard }],
    }),
    (Page::Albums, Empty {
        symbol: symbol("view-grid-symbolic", "rectangle.stack"),
        title: "No Albums Yet",
        text: "Give an album a name, then add photos to it from any folder.",
        buttons: &[Button { label: "New Album", action: Action::NewAlbum }],
    }),
    (Page::PeopleNoModel, Empty {
        symbol: symbol("system-users-symbolic", "person.2"),
        title: "No People Yet",
        text: "Numa finds the faces in your photos on {device}, with a face model it downloads once. Nothing is uploaded.",
        buttons: &[Button { label: "Download Face Model", action: Action::DownloadFaceModel }, Button { label: "Hide People", action: Action::HidePeople }],
    }),
    (Page::People, Empty {
        symbol: symbol("system-users-symbolic", "person.2"),
        title: "No People Yet",
        text: "People show here once Analyse has found the faces. Numa finds them on {device}; nothing is uploaded.",
        buttons: &[],
    }),
    (Page::HomeNotSetUp, Empty {
        symbol: symbol("go-home-symbolic", "house"),
        title: "Keep Your Photos at Home",
        text: "Every photo in the house on your own NAS, with links to share a trip or a gallery of proofs. Nothing goes to the cloud.",
        buttons: &[Button { label: "Set Up", action: Action::SetUpHome }],
    }),
    (Page::HomeNoFolders, Empty {
        symbol: symbol("go-home-symbolic", "house"),
        title: "No Folders at Numa Home Yet",
        text: "A folder kept at Numa Home shows here. Sync one from the Folders page.",
        buttons: &[],
    }),
    (Page::Places, Empty {
        symbol: symbol("mark-location-symbolic", "map"),
        title: "No Places Yet",
        text: "None of these photos says where it was taken. Photos from a phone, or a camera with GPS, show here on their own.",
        buttons: &[Button { label: "Look Again", action: Action::LookAgain }, Button { label: "Add a Track", action: Action::AddTrack }],
    }),
    (Page::Today, Empty {
        symbol: symbol("weather-clear-symbolic", "sun.max"),
        title: "All Caught Up",
        text: "Photos show here as they come in.",
        buttons: &[Button { label: "Import", action: Action::Import }],
    }),
    (Page::Album, Empty {
        symbol: symbol("image-x-generic-symbolic", "photo.on.rectangle"),
        title: "No Photos Yet",
        text: "Select photos in Photos or a folder, then choose Add to Album.",
        buttons: &[],
    }),
    (Page::TripNoDays, Empty {
        symbol: symbol("x-office-calendar-symbolic", "calendar"),
        title: "No Days Yet",
        text: "Add a day to write on, or add photos and Numa makes the days.",
        buttons: &[Button { label: "Add Days", action: Action::AddDays }],
    }),
    (Page::NoPhotos, Empty {
        symbol: symbol("image-x-generic-symbolic", "photo.on.rectangle"),
        title: "No Photos Here",
        text: "Photos show here once they are added.",
        buttons: &[],
    }),
    (Page::NoMatches, Empty {
        symbol: symbol("edit-find-symbolic", "magnifyingglass"),
        title: "No Matches",
        text: "No photos answer these filters.",
        buttons: &[],
    }),
    (Page::StillReading, Empty {
        symbol: symbol("edit-find-symbolic", "magnifyingglass"),
        title: "Still Reading",
        text: "Numa is still reading these photos for words. More show here as it goes.",
        buttons: &[],
    }),
    (Page::TidyUp, Empty {
        symbol: symbol("edit-clear-all-symbolic", "rectangle.stack.badge.minus"),
        title: "Nothing to Tidy Up",
        text: "Numa found nothing to choose. It looks again each time Tidy Up opens.",
        buttons: &[],
    }),
    (Page::TidyUpHere, Empty {
        symbol: symbol("edit-clear-all-symbolic", "rectangle.stack.badge.minus"),
        title: "Nothing to Tidy Up",
        text: "Numa found nothing to choose here. It looks again each time Tidy Up opens.",
        buttons: &[],
    }),
    (Page::TidyUpKind, Empty {
        symbol: symbol("edit-clear-all-symbolic", "rectangle.stack.badge.minus"),
        title: "Nothing to Tidy Up",
        text: "Nothing of this kind is waiting.",
        buttons: &[],
    }),
    (Page::NothingToAdd, Empty {
        symbol: symbol("image-x-generic-symbolic", "photo.on.rectangle"),
        title: "Nothing Else to Add",
        text: "Photos from other places come in with Add to Album.",
        buttons: &[],
    }),
    (Page::NothingToAddToDay, Empty {
        symbol: symbol("image-x-generic-symbolic", "photo.on.rectangle"),
        title: "Nothing Else to Add",
        text: "Every photo of the album is on this day already. Others come in with Add to Album.",
        buttons: &[],
    }),
    (Page::NoCameras, Empty {
        symbol: symbol("camera-photo-symbolic", "camera"),
        title: "No Cameras Yet",
        text: "Numa reads which camera took each photo when it scans the folder.",
        buttons: &[],
    }),
    (Page::HomeFailed, Empty {
        symbol: symbol("network-offline-symbolic", "wifi.exclamationmark"),
        title: "Numa Home Did Not Answer",
        text: "Check that Numa Home is on and on this network, then try again.",
        buttons: &[Button { label: "Try Again", action: Action::TryAgain }],
    }),
    (Page::CannotPlay, Empty {
        symbol: symbol("media-playback-stop-symbolic", "play.slash"),
        title: "Cannot Play",
        text: "Numa Home did not give this video, or {device} cannot play its format.",
        buttons: &[Button { label: "Try Again", action: Action::TryAgain }],
    }),
    (Page::CannotPlayLive, Empty {
        symbol: symbol("media-playback-stop-symbolic", "play.slash"),
        title: "Cannot Play",
        text: "Numa Home did not give the moving half of this photo, or {device} cannot play it.",
        buttons: &[Button { label: "Try Again", action: Action::TryAgain }],
    }),
    (Page::CouldNotOpen, Empty {
        symbol: symbol("dialog-warning-symbolic", "exclamationmark.triangle"),
        title: "Could Not Open",
        text: "Numa could not read this file.",
        buttons: &[],
    }),
    (Page::NoCameraData, Empty {
        symbol: symbol("camera-photo-symbolic", "camera"),
        title: "No Camera Data",
        text: "This file does not say which camera took it, or how.",
        buttons: &[],
    }),
    (Page::NoPresets, Empty {
        symbol: symbol("view-list-symbolic", "slider.horizontal.3"),
        title: "No Presets Yet",
        text: "Save the settings of a photo, or import presets from another raw developer.",
        buttons: &[],
    }),
    (Page::NoLuts, Empty {
        symbol: symbol("view-list-symbolic", "cube"),
        title: "No LUTs Yet",
        text: "Import a .cube or .3dl file from the menu above.",
        buttons: &[],
    }),
    (Page::GettingMap, Empty {
        symbol: symbol("mark-location-symbolic", "map"),
        title: "Getting the Map",
        text: "Numa downloads the map of the world once.",
        buttons: &[],
    }),
];

pub const PAGES: [Page; 27] = [
    Page::NoFolders,
    Page::Albums,
    Page::PeopleNoModel,
    Page::People,
    Page::HomeNotSetUp,
    Page::HomeNoFolders,
    Page::Places,
    Page::Today,
    Page::Album,
    Page::TripNoDays,
    Page::NoPhotos,
    Page::NoMatches,
    Page::StillReading,
    Page::TidyUp,
    Page::TidyUpHere,
    Page::TidyUpKind,
    Page::NothingToAdd,
    Page::NothingToAddToDay,
    Page::NoCameras,
    Page::HomeFailed,
    Page::CannotPlay,
    Page::CannotPlayLive,
    Page::CouldNotOpen,
    Page::NoCameraData,
    Page::NoPresets,
    Page::NoLuts,
    Page::GettingMap,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Setting {

    Display,

    CameraProfile,
    StartOnPhotos,

    OpenWithNuma,
    TakenWith,
    IAm,

    CheckCopiesAgain,

    UsageCounts,

    ApplicationsMenu,

    CheckForUpdates,

    Tethering,

    HdrExport,

    Trips,

    Proofs,
}

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub setting: Setting,
    pub title: &'static str,

    pub text: Option<&'static str>,

    pub on: &'static [Client],
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub title: &'static str,

    pub note: Option<&'static str>,
    pub rows: &'static [Row],
}

const ALL: &[Client] = &[Client::Linux, Client::Mac, Client::Ipad, Client::Iphone];
const DESKTOP: &[Client] = &[Client::Linux, Client::Mac];
const APPLE: &[Client] = &[Client::Mac, Client::Ipad, Client::Iphone];
const LINUX: &[Client] = &[Client::Linux];

const TETHERING: &[Client] = &[Client::Linux, Client::Mac, Client::Ipad];

pub const EXPERIMENT_TETHERING: &str = "experiment-tethering";
pub const EXPERIMENT_HDR_EXPORT: &str = "experiment-hdr-export";
pub const EXPERIMENT_TRIPS: &str = "experiment-trips";
pub const EXPERIMENT_PROOFS: &str = "experiment-proofs";

static TRIPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static PROOFS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn show_trips(on: bool) {
    TRIPS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn trips_shown() -> bool {
    TRIPS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn show_proofs(on: bool) {
    PROOFS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn proofs_shown() -> bool {
    PROOFS.load(std::sync::atomic::Ordering::Relaxed)
}

pub const GENERAL: &[Group] = &[
    Group {
        title: "Colour",
        note: None,
        rows: &[
            Row { setting: Setting::Display, title: "Display", text: None, on: ALL },
            Row { setting: Setting::CameraProfile, title: "Camera Profile", text: Some("What Automatic uses on every photo"), on: ALL },
        ],
    },
    Group {
        title: "Starting",
        note: None,
        rows: &[Row {
            setting: Setting::StartOnPhotos,
            title: "Start on Photos",
            text: Some("Numa opens on every photo rather than on Today."),
            on: ALL,
        }],
    },
    Group {
        title: "Opening Photos",
        note: None,
        rows: &[Row {
            setting: Setting::OpenWithNuma,
            title: "Open Photos with Numa",
            text: Some("RAW files, HEIF, JPEG, PNG, TIFF and WebP, double-clicked in the file manager, open in Numa's loupe."),
            on: DESKTOP,
        }],
    },
    Group {
        title: "Whose Photos Are Yours",
        note: Some("Only My Photographs on Today shows the photos taken with these cameras, or that you are in."),
        rows: &[
            Row { setting: Setting::TakenWith, title: "Taken With", text: None, on: ALL },
            Row { setting: Setting::IAm, title: "I Am", text: Some("Name yourself in People first, to be found in photos."), on: ALL },
        ],
    },
    Group {
        title: "Imports",
        note: Some("Every photo an import copied is read again and compared with its receipt. Only a photo that has changed is mentioned."),
        rows: &[Row {
            setting: Setting::CheckCopiesAgain,
            title: "Check Copies Again",
            text: Some("Once a month, while Numa is idle"),
            on: ALL,
        }],
    },
    Group {
        title: "Usage",
        note: None,
        rows: &[Row {
            setting: Setting::UsageCounts,
            title: "Help Improve Numa",
            text: Some("Anonymous counts of which features are used, with the app version, the system and the language. Nothing about your photos, and no way to tell who you are."),
            on: APPLE,
        }],
    },
    Group {
        title: "Applications Menu",
        note: None,
        rows: &[Row {
            setting: Setting::ApplicationsMenu,
            title: "Show Numa in the Applications Menu",
            text: None,
            on: LINUX,
        }],
    },
    Group {
        title: "Updates",
        note: None,
        rows: &[Row {
            setting: Setting::CheckForUpdates,
            title: "Check for New Versions",
            text: Some("Once a day, from the releases page on GitHub. Nothing about you or your photos is sent."),
            on: LINUX,
        }],
    },
];

pub const EXPERIMENTS: &[Group] = &[Group {
    title: "Experiments",
    note: Some("Features that are still being built and tried. Each stays out of sight until it is turned on here."),
    rows: &[
        Row {
            setting: Setting::Tethering,
            title: "Tethering",
            text: Some("Shoot Tethered and Live View: photos straight from a camera on its cable"),
            on: TETHERING,
        },
        Row {
            setting: Setting::HdrExport,
            title: "HDR Export",
            text: Some("An HDR switch in Export: JPEGs with brighter highlights on screens that can show them"),
            on: ALL,
        },
        Row {
            setting: Setting::Trips,
            title: "Trips",
            text: Some("Make a Trip: an album with days, a route and words, shared as a story or a card. Off, a trip is an ordinary album."),
            on: ALL,
        },
        Row {
            setting: Setting::Proofs,
            title: "Proofs",
            text: Some("Share as Proofs: a watermarked gallery for a client to choose from, and their picks back. Links already sent keep working."),
            on: ALL,
        },
    ],
}];

pub const CAMERA_PROFILES: [(crate::dcp::Automatic, &str, &str); 3] = [
    (crate::dcp::Automatic::Numa, "numa", "Numa's Own"),
    (crate::dcp::Automatic::Standard, "standard", "RawTherapee or Yours"),
    (crate::dcp::Automatic::Matrix, "matrix", "Camera Matrix"),
];

pub fn general(client: Client) -> Vec<(&'static Group, Vec<&'static Row>)> {
    shown(GENERAL, client)
}

pub fn experiment_settings(client: Client) -> Vec<(&'static Group, Vec<&'static Row>)> {
    shown(EXPERIMENTS, client)
}

fn shown(groups: &'static [Group], client: Client) -> Vec<(&'static Group, Vec<&'static Row>)> {
    groups
        .iter()
        .map(|group| (group, group.rows.iter().filter(|row| row.on.contains(&client)).collect::<Vec<_>>()))
        .filter(|(_, rows)| !rows.is_empty())
        .collect()
}

pub fn row(setting: Setting) -> &'static Row {
    GENERAL
        .iter()
        .chain(EXPERIMENTS)
        .flat_map(|group| group.rows)
        .find(|row| row.setting == setting)
        .expect("every setting has a row")
}

pub fn device(client: Client) -> &'static str {
    match client {
        Client::Linux => "this computer",
        Client::Mac => "this Mac",
        Client::Ipad => "this iPad",
        Client::Iphone => "this iPhone",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_page_has_one_line_and_two_buttons_at_most_without_dots() {
        for page in PAGES {
            let empty = empty(page);
            assert!(empty.buttons.len() <= 2, "{page:?}");
            assert!(!empty.text.contains('\n'), "{page:?}");
            for button in empty.buttons {
                assert!(!button.label.contains('…') && !button.label.contains("..."), "{page:?}: {}", button.label);
            }
        }
    }

    #[test]
    fn user_text_says_photo() {
        let empties = PAGES.iter().flat_map(|&page| {
            let empty = empty(page);
            [empty.title, empty.text]
        });
        let general = GENERAL.iter().chain(EXPERIMENTS).flat_map(|group| {
            group
                .rows
                .iter()
                .flat_map(|row| [Some(row.title), row.text])
                .chain([Some(group.title), group.note])
                .flatten()
        });
        for words in empties.chain(general) {

            let words = words.replace("Only My Photographs", "");
            assert!(!words.to_lowercase().contains("photograph"), "{words}");
        }
    }

    #[test]
    fn linux_sends_nothing() {
        assert!(general(Client::Linux)
            .iter()
            .all(|(_, rows)| rows.iter().all(|row| row.setting != Setting::UsageCounts)));
    }

    #[test]
    fn experiments_have_their_own_page() {
        assert!(general(Client::Linux).iter().all(|(group, _)| group.title != "Experiments"));
        let rows = |client| {
            experiment_settings(client)
                .iter()
                .flat_map(|(_, rows)| rows.iter().map(|row| row.setting))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(Client::Linux), [Setting::Tethering, Setting::HdrExport, Setting::Trips, Setting::Proofs]);
        assert_eq!(rows(Client::Iphone), [Setting::HdrExport, Setting::Trips, Setting::Proofs]);
    }
}
