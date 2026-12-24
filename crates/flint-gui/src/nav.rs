//! Where things are: five places down the left, and the pages inside each.

use crate::paint::Face;
use crate::{Kind, Model, Rect, Widget};

/// The width of the rail. Pages are laid out as if the window began at its right-hand edge.
pub const RAIL_W: i32 = 184;

/// The five places in the rail.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Home,
    Library,
    Player,
    Look,
    Settings,
}

impl Place {
    pub const ALL: [Place; 5] = [Place::Home, Place::Library, Place::Player, Place::Look, Place::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Place::Home => "Home",
            Place::Library => "Library",
            Place::Player => "Player",
            Place::Look => "Look",
            Place::Settings => "Settings",
        }
    }

    /// Its pages, in the order their tabs are drawn. The first is where it opens.
    pub fn pages(self) -> &'static [Tab] {
        match self {
            Place::Home => &[Tab::Sync],
            Place::Library => &[Tab::Check, Tab::Moods, Tab::SensMe],
            Place::Player => &[Tab::Player, Tab::Likes, Tab::Backup, Tab::Wifi],
            Place::Look => &[Tab::Themes, Tab::Palettes],
            Place::Settings => &[Tab::Setup, Tab::Settings, Tab::About],
        }
    }
}

/// A page.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    /// Home: what is new, will it fit, copy.
    #[default]
    Sync,
    Check,
    Moods,
    SensMe,
    /// What is on the player.
    Player,
    Likes,
    Backup,
    Wifi,
    Themes,
    Palettes,
    /// Settings ▸ the folders, the drives and what a copy carries.
    Setup,
    /// Settings ▸ Last.fm.
    Settings,
    About,
}

impl Tab {
    pub const ALL: [Tab; 13] = [
        Tab::Sync,
        Tab::Check,
        Tab::Moods,
        Tab::SensMe,
        Tab::Player,
        Tab::Likes,
        Tab::Backup,
        Tab::Wifi,
        Tab::Themes,
        Tab::Palettes,
        Tab::Setup,
        Tab::Settings,
        Tab::About,
    ];

    /// Its place in [`Tab::ALL`].
    pub fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    pub fn place(self) -> Place {
        Place::ALL.into_iter().find(|p| p.pages().contains(&self)).unwrap_or(Place::Home)
    }

    pub fn label(self) -> &'static str {
        match self {
            Tab::Sync => "Home",
            Tab::Check => "Check",
            Tab::Moods => "Moods",
            Tab::SensMe => "Lyrics and SensMe",
            Tab::Player => "Music",
            Tab::Likes => "Plays and likes",
            Tab::Backup => "Playlists and backup",
            Tab::Wifi => "Wi-Fi and radio",
            Tab::Themes => "Themes",
            Tab::Palettes => "Palettes",
            Tab::Setup => "Folders and drives",
            Tab::Settings => "Last.fm account",
            Tab::About => "Appearance and about",
        }
    }
}

/// How wide `text` is in `face`, by the estimate the window elides with.
pub fn text_w(face: Face, text: &str) -> i32 {
    (text.chars().count() as f32 * face.advance()).ceil() as i32
}

/// The rail: the name, the player in use, the places and, while something runs elsewhere, what.
pub(crate) fn rail(m: &Model, h: i32, out: &mut Vec<Widget>) {
    use crate::Id;
    let mut add = |id, rect, kind, text: String| out.push(Widget { id, rect, kind, text });
    add(Id::None, Rect::new(0, 0, RAIL_W, h), Kind::Rail, String::new());
    add(Id::None, Rect::new(22, 18, RAIL_W - 34, 28), Kind::Title, "Flint".into());
    let drives: Vec<String> = m.volumes.iter().flatten().map(|p| p.display().to_string()).collect();
    let lines = if drives.is_empty() {
        ["No player chosen".to_string(), String::new()]
    } else {
        [format!("Player {}", drives[0]), drives.get(1).map(|d| format!("Card {d}")).unwrap_or_default()]
    };
    for (i, line) in lines.into_iter().enumerate() {
        add(Id::None, Rect::new(22, 48 + i as i32 * 18, RAIL_W - 34, 18), Kind::Subtitle, line);
    }
    for (i, p) in Place::ALL.into_iter().enumerate() {
        add(
            Id::Place(p),
            Rect::new(10, 98 + i as i32 * 46, RAIL_W - 20, 40),
            Kind::Nav { active: m.tab.place() == p },
            p.label().into(),
        );
    }
    // A job on another page is still in sight, and one press away.
    if let Some(r) = m.running.iter().rev().find(|r| !r.job.pages().contains(&m.tab)) {
        add(Id::None, Rect::new(22, h - 98, RAIL_W - 34, 18), Kind::Subtitle, "Working on".into());
        let done = r.progress.map(|p| format!(" {}%", (p * 100.0) as i32)).unwrap_or_default();
        let page = r.job.pages()[0];
        add(
            Id::ShowJob,
            Rect::new(10, h - 76, RAIL_W - 20, 34),
            Kind::Tool { enabled: true },
            format!("{}{done}", page.label()),
        );
    }
    add(
        Id::None,
        Rect::new(22, h - 32, RAIL_W - 34, 18),
        Kind::Subtitle,
        format!("Version {}", env!("CARGO_PKG_VERSION")),
    );
}
