//! Sections: the pages a store is made of. Each has an address of its own (`/{slug}`) and
//! a view, the way its products or posts are laid out. A merchant lists them in the
//! Sections tab; without one, a store gets a section for each type of product it sells and
//! one for its posts. One of them is the front page.
use super::catalog::{Kind, valid_sku};
use serde::{Deserialize, Serialize};

/// How a section lays out what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    /// Cards.
    Grid,
    /// Compact rows.
    List,
    /// Upright covers.
    Shelf,
    /// Pictures of any proportion, side by side: products, posts or both.
    Gallery,
    /// One wide presentation under another.
    Showcase,
    /// Offers side by side, with all each gives.
    Plans,
    /// By date.
    Agenda,
    /// Places to take, by how many are free.
    Places,
    /// Gifts.
    Support,
    /// Goals and how much of each is raised.
    Campaigns,
    /// Posts, the newest first.
    Feed,
    /// Posts as files to open or download.
    Library,
    /// Posts as things to play.
    Media,
    /// Posts in the order of the sheet, by chapter.
    Course,
}
/// What an item of the sheet is, for a section to take or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Product,
    Post,
}
impl View {
    pub const NAMES: [&str; 14] = [
        "grid",
        "list",
        "shelf",
        "gallery",
        "showcase",
        "plans",
        "agenda",
        "places",
        "support",
        "campaigns",
        "feed",
        "library",
        "media",
        "course",
    ];
    const ALL: [View; 14] = [
        View::Grid,
        View::List,
        View::Shelf,
        View::Gallery,
        View::Showcase,
        View::Plans,
        View::Agenda,
        View::Places,
        View::Support,
        View::Campaigns,
        View::Feed,
        View::Library,
        View::Media,
        View::Course,
    ];
    pub fn parse(cell: &str) -> anyhow::Result<Self> {
        Self::NAMES
            .iter()
            .position(|name| cell.eq_ignore_ascii_case(name))
            .map(|at| Self::ALL[at])
            .ok_or_else(|| anyhow::anyhow!("View must be one of {}", Self::NAMES.join(", ")))
    }
    /// Whether the section is about `content`. A view of posts also takes products, which
    /// are offered beside them; a view of products has no place for a post.
    pub fn shows(self, content: Content) -> bool {
        let posts = matches!(
            self,
            Self::Feed | Self::Library | Self::Media | Self::Course
        );
        self == Self::Gallery || posts == (content == Content::Post)
    }
    /// The view a type of product is looked for in.
    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::Goods | Kind::Booking => Self::Grid,
            Kind::Software => Self::Showcase,
            Kind::Download => Self::Shelf,
            Kind::Subscription => Self::Plans,
            Kind::Service => Self::List,
            Kind::Ticket => Self::Agenda,
            Kind::Slot => Self::Places,
            Kind::Donation => Self::Support,
            Kind::Campaign => Self::Campaigns,
            Kind::Post => Self::Feed,
        }
    }
    /// The icon a section has when it names none.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Grid => "box",
            Self::List => "list",
            Self::Shelf => "book",
            Self::Gallery => "image",
            Self::Showcase => "app",
            Self::Plans => "users",
            Self::Agenda => "ticket",
            Self::Places => "flag",
            Self::Support => "heart",
            Self::Campaigns => "target",
            Self::Feed => "post",
            Self::Library => "download",
            Self::Media => "music",
            Self::Course => "course",
        }
    }
}
/// The icons a section may name. The storefront draws each (see `web/ui.js`).
pub const ICONS: [&str; 28] = [
    "app", "bag", "book", "box", "calendar", "chat", "clock", "course", "download", "file", "flag",
    "grid", "heart", "home", "image", "key", "list", "map", "music", "plane", "play", "post",
    "search", "store", "sun", "target", "ticket", "users",
];

/// A page of the store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// Its address: `/{slug}`.
    pub slug: String,
    pub title: String,
    pub description: String,
    pub view: View,
    pub icon: String,
    /// Listed. One that isn't keeps its items out of the store's pages: they are reached
    /// by their own addresses only.
    pub shown: bool,
}
/// Most sections a store has, and that one product is in.
pub const SECTIONS_MAX: usize = 50;
pub const PER_PRODUCT_MAX: usize = 5;
pub const SLUG_MAX: usize = 40;
/// Longest title and description of a section, in characters.
pub const TITLE_MAX: usize = 60;
pub const DESCRIPTION_MAX: usize = 300;

/// What Stor's own addresses begin with.
pub const RESERVED: [&str; 4] = ["healthz", "readyz", "v1", "media"];
/// A section's address: lowercase letters, digits and inner hyphens. The words Stor's own
/// addresses begin with can't be one.
pub fn valid_slug(slug: &str) -> bool {
    slug.len() <= SLUG_MAX
        && valid_sku(slug)
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !RESERVED.contains(&slug)
}

/// What a store without a Sections tab has: a section for each type of product, in the order
/// they first appear, and one for the posts. A store whose products only support its posts
/// begins with the posts.
pub fn automatic(kinds: &[Kind], posts: bool) -> Vec<Section> {
    let section = |kind: Kind| {
        let (slug, title) = match kind {
            Kind::Goods => ("goods", "Goods"),
            Kind::Software => ("software", "Software"),
            Kind::Download => ("downloads", "Downloads"),
            Kind::Subscription => ("membership", "Membership"),
            Kind::Service => ("services", "Services"),
            Kind::Booking => ("booking", "Booking"),
            Kind::Ticket => ("events", "Events"),
            Kind::Slot => ("places", "Places"),
            Kind::Donation => ("support", "Support"),
            Kind::Campaign => ("campaigns", "Campaigns"),
            Kind::Post => ("posts", "Posts"),
        };
        let view = View::of(kind);
        Section {
            slug: slug.into(),
            title: title.into(),
            description: String::new(),
            view,
            icon: view.icon().into(),
            shown: true,
        }
    };
    let mut sections: Vec<Section> = Vec::new();
    for kind in kinds {
        let next = section(*kind);
        if !sections.iter().any(|s| s.slug == next.slug) {
            sections.push(next);
        }
    }
    if posts {
        let feed = section(Kind::Post);
        if kinds.iter().all(|kind| supports(*kind)) {
            sections.insert(0, feed);
        } else {
            sections.push(feed);
        }
    }
    sections
}
/// Products that support what a store publishes.
fn supports(kind: Kind) -> bool {
    matches!(kind, Kind::Subscription | Kind::Donation)
}

/// The sections an item goes in: those it names, or when it names none the first that lays
/// out its type (then the first that takes it at all). `tab` says whether the merchant made
/// the sections: in automatic ones the products that support the posts stand beside them too.
pub fn place(
    named: &[String],
    kind: Kind,
    sections: &[Section],
    tab: bool,
) -> anyhow::Result<Vec<String>> {
    let content = if kind == Kind::Post {
        Content::Post
    } else {
        Content::Product
    };
    if named.is_empty() {
        let first = |fits: &dyn Fn(&Section) -> bool| {
            sections
                .iter()
                .filter(|s| s.shown)
                .find(|s| fits(s))
                .map(|s| s.slug.clone())
        };
        let mut found: Vec<String> = first(&|s| s.view == View::of(kind))
            .or_else(|| first(&|s| s.view.shows(content)))
            .into_iter()
            .collect();
        if !tab && supports(kind) {
            found.extend(first(&|s| s.view == View::Feed));
        }
        anyhow::ensure!(
            !found.is_empty(),
            "no section shows {}. Add one to Sections, or name one in Section",
            if content == Content::Post {
                "posts"
            } else {
                "products"
            }
        );
        return Ok(found);
    }
    for slug in named {
        let section = sections
            .iter()
            .find(|s| s.slug == *slug)
            .ok_or_else(|| anyhow::anyhow!("Section: {slug} is not in the Sections tab"))?;
        anyhow::ensure!(
            content == Content::Product || section.view.shows(Content::Post),
            "Section: {slug} shows products. Posts go in one whose View is feed, gallery, library, media or course"
        );
    }
    Ok(named.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn slugs(sections: &[Section]) -> Vec<&str> {
        sections.iter().map(|s| s.slug.as_str()).collect()
    }
    #[test]
    fn views_are_words_and_each_type_has_one() {
        for name in View::NAMES {
            let view = View::parse(name).unwrap();
            assert_eq!(serde_json::to_value(view).unwrap(), name);
            assert!(ICONS.contains(&view.icon()), "{name}");
        }
        assert_eq!(View::parse("Gallery").unwrap(), View::Gallery);
        assert!(View::parse("").is_err() && View::parse("carousel").is_err());
        assert!(View::Gallery.shows(Content::Post) && View::Gallery.shows(Content::Product));
        assert!(View::Course.shows(Content::Post) && !View::Course.shows(Content::Product));
    }
    #[test]
    fn a_store_without_the_tab_gets_a_section_for_each_type() {
        use Kind::*;
        let sections = automatic(&[Goods, Ticket, Goods], true);
        assert_eq!(slugs(&sections), ["goods", "events", "posts"]);
        // Products that only support the posts come after them, and beside them.
        let sections = automatic(&[Subscription, Donation], true);
        assert_eq!(slugs(&sections), ["posts", "membership", "support"]);
        let of = |kind, tab| place(&[], kind, &sections, tab).unwrap();
        assert_eq!(of(Subscription, false), ["membership", "posts"]);
        assert_eq!(of(Subscription, true), ["membership"]);
        assert_eq!(of(Post, false), ["posts"]);
        assert!(automatic(&[], false).is_empty());
    }
    #[test]
    fn an_item_goes_where_it_says_or_where_its_type_is_shown() {
        let section = |slug: &str, view, shown| Section {
            slug: slug.into(),
            title: slug.into(),
            description: String::new(),
            view,
            icon: "box".into(),
            shown,
        };
        let sections = [
            section("shop", View::Grid, true),
            section("events", View::Agenda, true),
            section("archive", View::Showcase, false),
        ];
        let at = |named: &[&str], kind| {
            let named: Vec<String> = named.iter().map(|s| s.to_string()).collect();
            place(&named, kind, &sections, true).map_err(|e| e.to_string())
        };
        assert_eq!(at(&[], Kind::Ticket).unwrap(), ["events"]);
        // No showcase is listed: the first section of products takes it.
        assert_eq!(at(&[], Kind::Software).unwrap(), ["shop"]);
        assert_eq!(at(&["archive"], Kind::Software).unwrap(), ["archive"]);
        assert!(
            at(&["blog"], Kind::Goods)
                .unwrap_err()
                .contains("blog is not in")
        );
        assert!(
            at(&["shop"], Kind::Post)
                .unwrap_err()
                .contains("shows products")
        );
        assert!(
            at(&[], Kind::Post)
                .unwrap_err()
                .contains("no section shows posts")
        );
    }
    #[test]
    fn a_section_has_a_plain_address() {
        for good in ["shop", "e-books", "2027", "p"] {
            assert!(valid_slug(good), "{good}");
        }
        let long = "x".repeat(SLUG_MAX + 1);
        for bad in [
            "", "Shop", "a b", "a.b", "-a", "a-", "healthz", "readyz", "v1", "media", "a/b", &long,
        ] {
            assert!(!valid_slug(bad), "{bad}");
        }
    }
}
