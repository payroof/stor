//! What Stor writes: the starting content of a new source's tabs, and the rows it appends.
use super::*;
use std::borrow::Cow;

/// A column's letters, as formulas name it: 0 is A, 26 is AA.
pub fn letter(mut column: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, char::from(b'A' + (column % 26) as u8));
        if column < 26 {
            return out;
        }
        column = column / 26 - 1;
    }
}
/// A row of `role` with the cells named, in the order of its columns.
fn row_of(role: &Role, cells: &[(&str, Cell)]) -> Vec<Cell> {
    role.columns
        .iter()
        .map(|column| {
            cells
                .iter()
                .find(|(name, _)| *name == column.name)
                .map_or(Cell::Empty, |(_, cell)| cell.clone())
        })
        .collect()
}

/// An Access row as Stor writes it: Revoked is an unticked checkbox, an access for good
/// has no Until, and a grant from the start of time no From.
pub fn access_row(grant: &Grant, product: &str) -> Vec<Cell> {
    let when = |t: Option<i64>| t.map_or(Cell::Empty, Cell::Date);
    row_of(
        &ACCESS,
        &[
            ("Key", text(grant.key.as_str())),
            ("SKU", text(&grant.sku)),
            ("Product", text(product)),
            ("From", when(Some(grant.starts_at).filter(|t| *t > 0))),
            ("Until", when(grant.ends_at)),
            ("Revoked", Cell::Check(false)),
            ("Order", text(&grant.order)),
        ],
    )
}
/// A tab of `role` with nothing but its header.
pub fn empty_template(role: &Role) -> Vec<Vec<Cell>> {
    vec![header(role)]
}

/// Where the samples' pictures and recordings are: this project's own site.
const ART: &str = concat!(env!("CARGO_PKG_HOMEPAGE"), "demo/");
/// Files of [`ART`], a line for each.
fn art(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| {
            if name.contains('.') {
                format!("{ART}{name}")
            } else {
                format!("{ART}{name}.svg")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A new Sections tab: a page of every View, to see them all in one store and keep the ones
/// that fit. Slug, title, view, icon (empty: the view's) and description.
const SAMPLE_SECTIONS: [[&str; 5]; 17] = [
    [
        "shop",
        "Shop",
        "grid",
        "bag",
        "Things to hold: cards with sizes, stock and tags.",
    ],
    [
        "apps",
        "Apps",
        "showcase",
        "",
        "Software, plugins and games, presented one by one.",
    ],
    [
        "books",
        "Books and templates",
        "shelf",
        "",
        "Files to keep, by their covers. They are downloaded once paid.",
    ],
    [
        "photos",
        "Photos",
        "gallery",
        "",
        "Pictures of any proportion, each with its licences.",
    ],
    [
        "listen",
        "Listen and watch",
        "media",
        "play",
        "Music, podcasts and video: a sample for everyone, the rest when it is unlocked.",
    ],
    [
        "blog",
        "Blog",
        "feed",
        "",
        "Posts: free, for members, or sold one by one.",
    ],
    [
        "library",
        "Library",
        "library",
        "",
        "Files and links to open or download, free or paid.",
    ],
    [
        "course",
        "Photo course",
        "course",
        "",
        "Lessons in order, by chapter. The first ones are free.",
    ],
    [
        "membership",
        "Membership",
        "plans",
        "",
        "Plans side by side. A plan opens the members' posts for as long as it lasts.",
    ],
    [
        "services",
        "Services",
        "list",
        "chat",
        "Work for hire, with packages and questions before it starts.",
    ],
    [
        "booking",
        "Booking",
        "grid",
        "calendar",
        "Rooms, courts and hours: pick a day and a time.",
    ],
    [
        "stays",
        "Stays",
        "grid",
        "home",
        "Flats by the hour, by the night and by the month.",
    ],
    [
        "travel",
        "Travel",
        "agenda",
        "plane",
        "Planes, trains and buses, with a seat of your choice.",
    ],
    [
        "events",
        "Events",
        "agenda",
        "",
        "Concerts, matches and workshops by date: a seat in a hall or a stadium, or no seats at all.",
    ],
    [
        "advertise",
        "Advertise",
        "places",
        "",
        "Places held for a while: ads on a page, a mention in a video, a desk.",
    ],
    [
        "projects",
        "Projects",
        "campaigns",
        "",
        "Goals to reach together. Stor counts every confirmed payment.",
    ],
    [
        "support",
        "Support",
        "support",
        "",
        "A thank-you of any size.",
    ],
];
pub fn sections_template() -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&SECTIONS)];
    rows.extend(
        SAMPLE_SECTIONS.map(|[slug, title, view, icon, description]| {
            row_of(
                &SECTIONS,
                &[
                    ("Section", text(slug)),
                    ("Show", Cell::Check(true)),
                    ("Title", text(title)),
                    ("View", text(view)),
                    ("Icon", text(icon)),
                    ("Description", text(description)),
                ],
            )
        }),
    );
    rows
}

struct Sample {
    sku: &'static str,
    title: &'static str,
    kind: &'static str,
    section: &'static str,
    slug: &'static str,
    price: &'static str,
    duration: &'static str,
    /// Stock, or Seats with a Duration that ends.
    quantity: &'static str,
    /// The title of one of [`SAMPLE_MAPS`].
    map: &'static str,
    hours: &'static str,
    goal: &'static str,
    /// Days from now it takes place in, at seven in the evening, or a campaign ends.
    in_days: Option<i64>,
    details: &'static str,
    tags: &'static str,
    description: &'static str,
    /// Names of [`ART`].
    images: &'static [&'static str],
    files: &'static [&'static str],
    delivery: &'static str,
    ask: &'static str,
}
const SAMPLE: Sample = Sample {
    sku: "",
    title: "",
    kind: "",
    section: "",
    slug: "",
    price: "",
    duration: "",
    quantity: "",
    map: "",
    hours: "",
    goal: "",
    in_days: None,
    details: "",
    tags: "",
    description: "",
    images: &[],
    files: &[],
    delivery: "",
    ask: "",
};
/// Products of each Type, to show what a store looks like and how each is filled in.
const SAMPLES: [Sample; 45] = [
    Sample {
        sku: "mug",
        title: "Enamel mug",
        kind: "goods",
        section: "shop",
        price: "18 USD",
        quantity: "40",
        details: "Volume: 350 ml\nMaterial: Enamelled steel",
        tags: "Kitchen, Gifts",
        description: "Light, hard to break, and good by a fire.",
        images: &["mug"],
        delivery: "Thank you! Your mug is posted within two days (sample).",
        ask: "Name and postal address\nNote for us (optional)",
        ..SAMPLE
    },
    Sample {
        sku: "t-shirt",
        title: "Sunset T-shirt",
        kind: "goods",
        section: "shop",
        slug: "sunset-t-shirt",
        price: "S: 25 USD\nM: 25 USD\nL: 25 USD\nXL: 28 USD",
        quantity: "S: 10\nM: 20\nL: 20\nXL: 0",
        details: "Material: Organic cotton\nFit: Regular",
        tags: "Clothes",
        description: "Heavy cotton, printed by hand. Each size has its own Stock: XL is sold out.",
        images: &["tee-back", "tee-front"],
        delivery: "Thank you! Your T-shirt is on its way (sample).",
        ask: "Name and postal address",
        ..SAMPLE
    },
    Sample {
        sku: "tote-bag",
        title: "Tote bag",
        kind: "goods",
        section: "shop",
        price: "15 USD",
        quantity: "8",
        details: "Size: 38 × 42 cm\nMaterial: Canvas",
        tags: "Clothes, Gifts",
        description: "Carries the shopping, or twelve records.",
        images: &["tote"],
        delivery: "Thank you! Your bag is on its way (sample).",
        ask: "Name and postal address",
        ..SAMPLE
    },
    Sample {
        sku: "stickers",
        title: "Sticker pack",
        kind: "goods",
        section: "shop",
        price: "3 TOKEN",
        quantity: "200",
        details: "In a pack: 5",
        tags: "Gifts",
        description: "Five vinyl stickers, posted anywhere. This one is priced in a token.",
        images: &["stickers"],
        delivery: "Thank you! Your stickers are posted within two days (sample).",
        ask: "Name and postal address",
        ..SAMPLE
    },
    Sample {
        sku: "poster",
        title: "Mountain poster",
        kind: "goods",
        section: "shop",
        price: "A3: 20 USD\nA2: 32 USD",
        details: "Paper: 200 g, matt\nFrame: Not included",
        tags: "Home, Gifts",
        description: "Printed when you order it, so there is no Stock to run out of.",
        images: &["poster"],
        delivery: "Thank you! Your poster is being printed (sample).",
        ask: "Name and postal address",
        ..SAMPLE
    },
    Sample {
        sku: "notes-app",
        title: "Super Notes",
        kind: "software",
        section: "apps",
        price: "Personal: 45 USD\nTeam: 149 USD",
        duration: "lifetime",
        details: "Platforms: macOS, Windows, Linux\nVersion: 2.4\nUpdates: Free for life",
        tags: "macOS, Windows, Linux",
        description: "Notes that stay on your computer, and are found in a blink.\n\n## Fast\nOpens at once and works offline. A library of a hundred thousand notes is searched as you type.\n\n## Yours\nPlain files in a folder of your own. No account, no cloud, nothing to cancel.\n\n## What you get\n- **Personal**: two computers\n- **Team**: ten computers and priority support",
        images: &["app-notes", "app-search", "app-boards"],
        files: &["icons.zip"],
        delivery: "Your access key is the license: paste it into the app (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "boards-pro",
        title: "Boards Pro",
        kind: "software",
        section: "apps",
        price: "Monthly: 8 USD\nYearly: 80 USD",
        duration: "Monthly: 1 month\nYearly: 1 year",
        details: "Platforms: Web, macOS\nTeam: Up to 5 people",
        tags: "macOS, Web",
        description: "Plan a project on a board that keeps up with you.\n\n- As many boards as you like\n- Works offline\n- Your app checks the key with `GET /v1/access`",
        images: &["app-boards", "app-search"],
        delivery: "Your access key signs you in (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "puzzle-plugin",
        title: "Puzzle plugin",
        kind: "software",
        section: "apps",
        price: "19 USD",
        duration: "lifetime",
        details: "Works with: Super Notes\nLicense: One person",
        tags: "Plugins",
        description: "Links your notes into a map, piece by piece.",
        images: &["plugin"],
        files: &["icons.zip"],
        delivery: "Unpack the archive into the plugins folder (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "starter-guide",
        title: "Crypto payments guide",
        kind: "download",
        section: "books",
        price: "12 USD",
        details: "Format: PDF\nPages: 60\nLanguage: English",
        tags: "Books",
        description: "Wallets, networks, fees and confirmations, explained without jargon.\n\n1. Your first wallet\n2. Choosing a network\n3. Getting paid",
        images: &["book-guide"],
        files: &["checklist.pdf"],
        delivery: "Happy reading! Your file is below.",
        ..SAMPLE
    },
    Sample {
        sku: "sheet-templates",
        title: "Sheet templates",
        kind: "download",
        section: "books",
        price: "9 USD",
        details: "Format: Google Sheets, XLSX\nIn the set: 12",
        tags: "Templates",
        description: "Budgets, calendars and trackers to copy and change.",
        images: &["book-templates"],
        files: &["checklist.pdf"],
        delivery: "Make a copy of each sheet before you change it (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "grotesk-font",
        title: "Alpine Grotesk",
        kind: "download",
        section: "books",
        price: "Desktop: 29 USD\nWeb: 49 USD",
        details: "Format: OTF, WOFF2\nStyles: 8",
        tags: "Fonts, Design",
        description: "A plain, friendly typeface with eight weights.",
        images: &["book-font"],
        files: &["icons.zip"],
        delivery: "The archive holds the font files and the license (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "print-models",
        title: "Models to print",
        kind: "download",
        section: "books",
        price: "14 USD",
        details: "Format: STL, 3MF\nIn the set: 20",
        tags: "3D, Design",
        description: "Boxes, hooks and hinges that print without supports.",
        images: &["book-models"],
        files: &["icons.zip"],
        delivery: "Print the calibration cube first (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "misty-ridges",
        title: "Misty ridges",
        kind: "download",
        section: "photos",
        price: "Personal: 6 USD\nCommercial: 25 USD",
        details: "Size: 4000 × 5300\nFormat: JPEG",
        tags: "Nature, Mountains",
        description: "The preview is for everyone. The original in full size is among the Files: only its buyers get it.",
        images: &["photo-mountains"],
        files: &["photo-mountains"],
        delivery: "Thank you! Your license is this order.",
        ..SAMPLE
    },
    Sample {
        sku: "low-sun",
        title: "Low sun",
        kind: "download",
        section: "photos",
        price: "Personal: 6 USD\nCommercial: 25 USD",
        details: "Size: 6000 × 3750\nFormat: JPEG",
        tags: "Nature, Sea",
        description: "The original in full size, without a watermark.",
        images: &["photo-sea"],
        files: &["photo-sea"],
        delivery: "Thank you! Your license is this order.",
        ..SAMPLE
    },
    Sample {
        sku: "pine-forest",
        title: "Pine forest",
        kind: "download",
        section: "photos",
        price: "Personal: 6 USD\nCommercial: 25 USD",
        details: "Size: 5000 × 5000\nFormat: JPEG",
        tags: "Nature, Forest",
        description: "The original in full size, without a watermark.",
        images: &["photo-forest"],
        files: &["photo-forest"],
        delivery: "Thank you! Your license is this order.",
        ..SAMPLE
    },
    Sample {
        sku: "late-lights",
        title: "Late lights",
        kind: "download",
        section: "photos",
        price: "Personal: 6 USD\nCommercial: 25 USD",
        details: "Size: 4000 × 4900\nFormat: JPEG",
        tags: "City, Night",
        description: "The original in full size, without a watermark.",
        images: &["photo-city"],
        files: &["photo-city"],
        delivery: "Thank you! Your license is this order.",
        ..SAMPLE
    },
    Sample {
        sku: "warm-dunes",
        title: "Warm dunes",
        kind: "download",
        section: "photos",
        price: "Personal: 6 USD\nCommercial: 25 USD",
        details: "Size: 6000 × 3500\nFormat: JPEG",
        tags: "Nature, Desert",
        description: "The original in full size, without a watermark.",
        images: &["photo-desert"],
        files: &["photo-desert"],
        delivery: "Thank you! Your license is this order.",
        ..SAMPLE
    },
    Sample {
        sku: "northern-lights",
        title: "Northern lights",
        kind: "download",
        section: "photos",
        price: "Personal: 6 USD\nCommercial: 25 USD",
        details: "Size: 5000 × 5000\nFormat: JPEG",
        tags: "Nature, Night",
        description: "The original in full size, without a watermark.",
        images: &["photo-aurora"],
        files: &["photo-aurora"],
        delivery: "Thank you! Your license is this order.",
        ..SAMPLE
    },
    Sample {
        sku: "photo-course",
        title: "Photo course",
        kind: "download",
        section: "course, books",
        price: "49 USD",
        duration: "lifetime",
        details: "Lessons: 5\nLevel: Beginner",
        tags: "Courses",
        description: "From the first frame to a finished picture, in five short lessons. Buying it opens every lesson in the Photo course section for good.",
        images: &["lesson-start"],
        delivery: "Welcome! The lessons are open now.",
        ..SAMPLE
    },
    Sample {
        sku: "membership",
        title: "Member",
        kind: "subscription",
        section: "membership, blog, listen",
        price: "Monthly: 10 USD\nYearly: 100 USD",
        duration: "Monthly: 1 month\nYearly: 1 year",
        description: "Every members' post and recording.\n\n- New posts every week\n- The whole archive\n- Renew when you like, nothing is charged by itself",
        images: &["members"],
        delivery: "Welcome! The members' posts are open now.",
        ..SAMPLE
    },
    Sample {
        sku: "patron",
        title: "Patron",
        kind: "subscription",
        section: "membership",
        price: "25 USD",
        duration: "1 month",
        quantity: "30",
        description: "All a member has, and more.\n\n- A monthly live session\n- Your name in the credits\n- Thirty seats, so there is time for everyone",
        images: &["members"],
        delivery: "Welcome! The next live session: https://example.com/live (sample)",
        ask: "Your name for the credits (optional)",
        ..SAMPLE
    },
    Sample {
        sku: "logo-design",
        title: "Logo design",
        kind: "service",
        section: "services",
        price: "Basic: 150 USD\nStandard: 300 USD\nPremium: 600 USD",
        quantity: "Basic: 5\nStandard: 3\nPremium: 1",
        details: "Ready in: 7 days\nRevisions: 2 to 5",
        description: "A mark that works on a sign and on a phone.\n\n- **Basic**: one idea, two revisions\n- **Standard**: three ideas and a colour palette\n- **Premium**: all of that and a brand book",
        images: &["service-design", "sketch-3"],
        delivery: "Thank you! The first ideas come within three days (sample).",
        ask: "What is the name?\nWhat do you do, and for whom?\nLinks to logos you like (optional)",
        ..SAMPLE
    },
    Sample {
        sku: "translation",
        title: "Translation",
        kind: "service",
        section: "services",
        price: "30 USD",
        details: "Ready in: 2 days\nLanguages: English, Spanish, German",
        description: "One page of up to 300 words by a person, not a machine. For more pages, buy more units.",
        images: &["service-translate"],
        delivery: "Send your text to text@example.com with this order's number (sample).",
        ask: "From which language into which?",
        ..SAMPLE
    },
    Sample {
        sku: "consulting",
        title: "One-hour call",
        kind: "booking",
        section: "booking, services",
        price: "150 USD",
        hours: "Mon-Thu: 10:00-13:00, 14:00-17:00\nFri: 10:00-13:00\nLength: 1 hour\nZone: Europe/Berlin\nNotice: 4 hours",
        details: "Length: 60 minutes\nWhere: Video call",
        tags: "Online",
        description: "A call about payments, wallets or your product. Pick a day and an hour that suit you.\n\n- Send your questions ahead\n- Notes and a recording the same day",
        images: &["service-call"],
        delivery: "Join at the time you picked: https://example.com/call (sample)",
        ask: "What would you like to talk about?",
        ..SAMPLE
    },
    Sample {
        sku: "photo-studio",
        title: "Photo studio",
        kind: "booking",
        section: "booking",
        price: "40 USD",
        hours: "Daily: 09:00-21:00\nLength: 1 hour\nZone: Europe/Berlin\nAhead: 21 days\nNotice: 2 hours",
        details: "For: Up to 6 people\nFloor: 60 m²\nLight: Two lamps and a window",
        tags: "Rooms",
        description: "A white wall, good light and a kettle. Take as many hours in a row as you need.",
        images: &["room-studio"],
        delivery: "The door code comes an hour before you do (sample).",
        ask: "Name and phone",
        ..SAMPLE
    },
    Sample {
        sku: "meeting-room",
        title: "Meeting room",
        kind: "booking",
        section: "booking",
        price: "25 USD",
        hours: "Mon-Fri: 08:00-20:00\nLength: 2 hours\nZone: Europe/Berlin\nAhead: 14 days",
        details: "For: Up to 10 people\nScreen: 65 inches",
        tags: "Rooms",
        description: "A long table, a screen and quiet.",
        images: &["room-meeting"],
        delivery: "Ask for the key at the front desk (sample).",
        ask: "Name and company",
        ..SAMPLE
    },
    Sample {
        sku: "tennis-court",
        title: "Tennis court",
        kind: "booking",
        section: "booking",
        price: "20 USD",
        quantity: "2",
        hours: "Mon-Fri: 16:00-22:00\nSat-Sun: 08:00-22:00\nLength: 1 hour\nZone: Europe/Berlin\nAhead: 14 days",
        details: "Courts: 2\nSurface: Clay",
        tags: "Sport",
        description: "Two courts, so its Stock is 2: each hour can be booked twice.",
        images: &["room-court"],
        delivery: "The courts are behind the main building (sample).",
        ask: "Name",
        ..SAMPLE
    },
    Sample {
        sku: "city-flat",
        title: "City flat by the hour",
        kind: "booking",
        section: "stays",
        price: "18 USD",
        hours: "Daily: 08:00-22:00\nLength: 1 hour\nZone: Europe/Berlin\nAhead: 14 days\nNotice: 1 hour",
        details: "Guests: Up to 4\nSize: 38 m²\nWhere: By the main station",
        tags: "By the hour",
        description: "A place to work, rest or meet between two trains. Take as many hours as you need.\n\n- Fast internet and a desk\n- Shower and fresh towels\n- Kitchen with coffee",
        images: &["stay-hour"],
        delivery: "The door code comes an hour before you do (sample).",
        ask: "Name and phone\nHow many guests?",
        ..SAMPLE
    },
    Sample {
        sku: "old-town-flat",
        title: "Old town flat by the night",
        kind: "booking",
        section: "stays",
        price: "95 USD",
        hours: "Daily: 15:00-11:00\nLength: 1 night\nZone: Europe/Berlin\nAhead: 120 days\nNotice: 3 hours",
        details: "Guests: Up to 4\nBedrooms: 2\nSize: 64 m²\nPets: Welcome",
        tags: "By the night",
        description: "Two bedrooms over a quiet square, five minutes from everything. Pick the day you arrive, then the day you leave.\n\n- Linen and towels\n- Washing machine\n- A cot on request",
        images: &["stay-night"],
        delivery: "Your address and door code are on their way (sample).",
        ask: "Name and phone\nHow many guests?",
        ..SAMPLE
    },
    Sample {
        sku: "loft-by-the-month",
        title: "Loft by the month",
        kind: "slot",
        section: "stays",
        price: "Studio: 900 USD\nOne bedroom: 1300 USD",
        duration: "1 month",
        quantity: "Studio: 3\nOne bedroom: 1",
        details: "Deposit: None\nBills: Included\nShortest stay: 1 month",
        tags: "By the month",
        description: "Furnished, with everything paid for. Take several months at once, and renew before they end to stay on: the flat is yours for as long as you hold it.\n\n- **Studio**: 32 m², three of them\n- **One bedroom**: 51 m² under the roof",
        images: &["stay-month"],
        delivery: "Welcome home! We write to you about the keys today (sample).",
        ask: "Name and phone\nWhen would you like to move in?",
        ..SAMPLE
    },
    Sample {
        sku: "flight-lisbon",
        title: "Berlin to Lisbon",
        kind: "ticket",
        section: "travel",
        price: "Economy: 89 USD\nExtra legroom: 119 USD\nBusiness: 260 USD",
        map: "Plane",
        in_days: Some(21),
        details: "Flight: ST 204\nArrives: 21:55\nBag: 8 kg in the cabin",
        tags: "Plane",
        description: "Seats are drawn in the Plane tab. Another flight is another row with the same Map, its own Date and its own prices.",
        images: &["travel-plane"],
        delivery: "Your boarding pass comes the day before you fly (sample).",
        ask: "Passengers' names, as in their passports",
        ..SAMPLE
    },
    Sample {
        sku: "train-coast",
        title: "Night train to the coast",
        kind: "ticket",
        section: "travel",
        price: "Second class: 39 USD\nFirst class: 79 USD",
        map: "Train",
        in_days: Some(9),
        details: "Train: 41\nArrives: 07:10\nBicycles: Coach 5",
        tags: "Train",
        description: "Pick a coach, then your seat in it. The Train tab draws each coach as one cell: how many rows it has, and how many seats on each side of the aisle.",
        images: &["travel-train"],
        delivery: "Show this order to the conductor (sample).",
        ask: "Passengers' names",
        ..SAMPLE
    },
    Sample {
        sku: "bus-mountains",
        title: "Bus to the mountains",
        kind: "ticket",
        section: "travel",
        price: "Seat: 14 USD\nFront seat: 18 USD",
        map: "Bus",
        in_days: Some(5),
        details: "From: Central station, bay 7\nArrives: 22:30\nLuggage: One suitcase",
        tags: "Bus",
        description: "Forty-five seats, drawn one by one in the Bus tab.",
        images: &["travel-bus"],
        delivery: "Show this order to the driver (sample).",
        ask: "Passengers' names",
        ..SAMPLE
    },
    Sample {
        sku: "evening-show",
        title: "An evening show",
        kind: "ticket",
        section: "events",
        price: "Standard: 20 USD\nFront: 35 USD\nBox: 90 USD",
        map: "Hall",
        in_days: Some(30),
        details: "Where: Main hall\nDoors: 18:00\nLength: 2 hours",
        tags: "Music",
        description: "Seats are drawn in the Hall tab. Another evening is another row with the same Map and its own prices.",
        images: &["event-concert"],
        delivery: "Show this order at the door (sample).",
        ask: "Name on the tickets",
        ..SAMPLE
    },
    Sample {
        sku: "football-final",
        title: "Football: the cup final",
        kind: "ticket",
        section: "events",
        price: "Upper: 25 USD\nLower: 45 USD\nFan stand: 20 USD\nClub: 120 USD",
        map: "Stadium",
        in_days: Some(35),
        details: "Where: City stadium\nGates: 17:00\nSeats: 23,872",
        tags: "Sport, Football",
        description: "Pick a block of the stadium, then your seats in it. The Stadium tab draws every block as one cell, so a stadium of any size is a small table.",
        images: &["event-football"],
        delivery: "Show this order at the gate (sample).",
        ask: "Name on the tickets",
        ..SAMPLE
    },
    Sample {
        sku: "basketball-night",
        title: "Basketball: league night",
        kind: "ticket",
        section: "events",
        price: "Balcony: 22 USD\nStands: 48 USD\nCourtside: 180 USD",
        map: "Arena",
        in_days: Some(17),
        details: "Where: The arena\nDoors: 18:00",
        tags: "Sport, Basketball",
        description: "The first of two games in one arena: both use the Arena tab, each with prices and sales of its own.",
        images: &["event-basketball"],
        delivery: "Show this order at the door (sample).",
        ask: "Name on the tickets",
        ..SAMPLE
    },
    Sample {
        sku: "hockey-derby",
        title: "Hockey: the derby",
        kind: "ticket",
        section: "events",
        price: "Balcony: 28 USD\nStands: 60 USD\nCourtside: 140 USD",
        map: "Arena",
        in_days: Some(24),
        details: "Where: The arena\nDoors: 17:30\nBring: Something warm",
        tags: "Sport, Hockey",
        description: "The same Arena tab as the basketball, on ice.",
        images: &["event-hockey"],
        delivery: "Show this order at the door (sample).",
        ask: "Name on the tickets",
        ..SAMPLE
    },
    Sample {
        sku: "meetup",
        title: "Community meetup",
        kind: "ticket",
        section: "events",
        price: "Entry: 10 USD\nEntry and dinner: 30 USD\nOnline: 5 USD",
        quantity: "Entry: 80\nEntry and dinner: 20",
        in_days: Some(45),
        details: "Where: The old library, and online",
        tags: "Talks",
        description: "Talks, questions and time to meet. No seats to choose: a ticket lets you in.",
        images: &["event-meetup"],
        delivery: "Show this order at the door. The stream: https://example.com/live (sample)",
        ask: "Name on the ticket",
        ..SAMPLE
    },
    Sample {
        sku: "clay-workshop",
        title: "Clay workshop",
        kind: "ticket",
        section: "events",
        price: "55 USD",
        quantity: "12",
        in_days: Some(12),
        details: "Where: The studio\nLength: 3 hours\nBring: An apron",
        tags: "Workshops",
        description: "Make a bowl, glaze it, and take it home a week later.",
        images: &["event-workshop"],
        delivery: "See you at the studio (sample).",
        ask: "Name on the ticket",
        ..SAMPLE
    },
    Sample {
        sku: "website-ads",
        title: "Ads on our website",
        kind: "slot",
        section: "advertise",
        price: "Banner: 200 USD\nSidebar: 80 USD\nSponsor: 50 USD",
        duration: "1 month",
        map: "Website",
        details: "Audience: 20,000 readers a month\nFormat: PNG or SVG, no animation",
        description: "The page is drawn in the Website tab, with each place where it is seen. One advertiser holds a place at a time, and renews it before it ends to keep it.",
        images: &["ads-website"],
        delivery: "Send your picture to ads@example.com (sample)",
        ask: "Where should it link to?",
        ..SAMPLE
    },
    Sample {
        sku: "video-mention",
        title: "A mention in a video",
        kind: "slot",
        section: "advertise",
        price: "300 USD",
        duration: "1 week",
        quantity: "1",
        details: "Length: 30 seconds\nAudience: 50,000 views",
        description: "One sponsor a week, in the first minute of the video.",
        images: &["ads-video"],
        delivery: "Send your text to ads@example.com (sample)",
        ask: "What do you advertise?",
        ..SAMPLE
    },
    Sample {
        sku: "desk",
        title: "A desk of your own",
        kind: "slot",
        section: "advertise, booking",
        price: "Window: 220 USD\nDesk: 160 USD",
        duration: "1 month",
        map: "Workspace",
        details: "Open: Day and night\nIncluded: Coffee and internet",
        tags: "Rooms",
        description: "The room is drawn in the Workspace tab. Your desk stays yours for as long as you renew it.",
        images: &["room-meeting"],
        delivery: "Your door card is waiting at the front desk (sample).",
        ask: "Name and phone",
        ..SAMPLE
    },
    Sample {
        sku: "short-film",
        title: "Help us finish a short film",
        kind: "campaign",
        section: "projects",
        price: "A credit: 10 USD\nA download: 25 USD\nA day on set: 200 USD",
        goal: "6500 USD",
        quantity: "A day on set: 5",
        in_days: Some(40),
        details: "Length: 18 minutes\nReady: In the autumn",
        description: "Nine days are shot, three are left. What you give pays for the crew, the food and the sound.\n\n## What you get\n- **A credit**: your name at the end\n- **A download**: the film a week before anyone else\n- **A day on set**: come and see how it is made\n\nThe money reaches us as you send it, whether the goal is met or not.",
        images: &["campaign-film"],
        delivery: "Thank you! We write to you when the film is ready (sample).",
        ask: "Your name for the credits (optional)",
        ..SAMPLE
    },
    Sample {
        sku: "school-garden",
        title: "A garden for the school",
        kind: "campaign",
        section: "projects",
        price: "5 USD",
        goal: "1200 USD",
        details: "Where: Behind the gym",
        description: "Soil, seeds and tools for sixty children. One unit is five dollars: give as many as you like.",
        images: &["campaign-garden"],
        delivery: "Thank you! The first tomatoes are in July (sample).",
        ..SAMPLE
    },
    Sample {
        sku: "support",
        title: "Buy us a coffee",
        kind: "donation",
        section: "support, blog",
        price: "Coffee: 5 USD\nLunch: 15 USD\nHosting: 50 USD\nAny amount: 1 USD",
        description: "A thank-you that keeps the work going. For an amount of your own, take *Any amount* and say how many dollars.",
        images: &["coffee"],
        delivery: "Thank you for your support!",
        ..SAMPLE
    },
];

/// A cell of an example of a map: where it stands (row, column), how many rows and columns
/// it takes, and what it says.
type Drawn = ((usize, usize), (usize, usize), Cow<'static, str>);
/// A cell of one place in the sheet.
fn one(row: usize, column: usize, text: impl Into<Cow<'static, str>>) -> Drawn {
    ((row, column), (1, 1), text.into())
}
/// An example of a map: rows of seats, a stadium, a page.
pub struct SampleMap {
    pub title: &'static str,
    drawn: fn() -> Vec<Drawn>,
    /// What the names in its cells are, to tint them.
    names: &'static [&'static str],
}
pub static SAMPLE_MAPS: [SampleMap; 8] = [
    SampleMap {
        title: "Hall",
        drawn: hall,
        names: &["Standard", "Front", "Box"],
    },
    SampleMap {
        title: "Stadium",
        drawn: stadium,
        names: &["Upper", "Lower", "Fan stand", "Club"],
    },
    SampleMap {
        title: "Arena",
        drawn: arena,
        names: &["Balcony", "Stands", "Courtside"],
    },
    SampleMap {
        title: "Plane",
        drawn: plane,
        names: &["Economy", "Extra legroom", "Business"],
    },
    SampleMap {
        title: "Train",
        drawn: train,
        names: &["First class", "Second class"],
    },
    SampleMap {
        title: "Bus",
        drawn: bus,
        names: &["Seat", "Front seat"],
    },
    SampleMap {
        title: "Website",
        drawn: website,
        names: &["Banner", "Sidebar", "Sponsor"],
    },
    SampleMap {
        title: "Workspace",
        drawn: workspace,
        names: &["Window", "Desk"],
    },
];
/// Eight rows of ten seats with an aisle, boxes at the sides.
fn hall() -> Vec<Drawn> {
    let mut cells: Vec<Drawn> = vec![((0, 3), (1, 11), "STAGE".into())];
    for (at, name) in ["A", "B", "C", "D", "E", "F", "G", "H"]
        .into_iter()
        .enumerate()
    {
        let row = at + 2;
        cells.push(one(row, 2, name));
        for seat in 0..10 {
            // The aisle is a gap after the fifth seat.
            let column = 3 + seat + usize::from(seat >= 5);
            let tier = if at < 2 { "Front" } else { "Standard" };
            cells.push(one(row, column, tier));
        }
    }
    for (row, left, right) in [
        (2, "Box | Box 1 | For four", "Box | Box 2 | For four"),
        (6, "Box | Box 3 | For four", "Box | Box 4 | For four"),
    ] {
        cells.push(((row, 0), (3, 2), left.into()));
        cells.push(((row, 14), (3, 2), right.into()));
    }
    cells
}
/// The cells around a rectangle whose first cell is `top`, `left`, clockwise from there.
fn ring(top: usize, left: usize, height: usize, width: usize) -> Vec<(usize, usize)> {
    let (bottom, right) = (top + height - 1, left + width - 1);
    (left..right)
        .map(|c| (top, c))
        .chain((top..bottom).map(|r| (r, right)))
        .chain((left + 1..=right).rev().map(|c| (bottom, c)))
        .chain((top + 1..=bottom).rev().map(|r| (r, left)))
        .collect()
}
/// Two rings of blocks around a pitch, shown as an oval.
fn stadium() -> Vec<Drawn> {
    let mut cells = vec![one(0, 0, "Shape: oval"), ((4, 2), (6, 12), "PITCH".into())];
    for (n, (row, column)) in ring(2, 0, 10, 16).into_iter().enumerate() {
        cells.push(one(
            row,
            column,
            format!("Upper | {} | 18 rows of 18", 201 + n),
        ));
    }
    for (n, (row, column)) in ring(3, 1, 8, 14).into_iter().enumerate() {
        let seats = match (row, column) {
            (3 | 10, 6..=9) => "Club | {} | 8 rows of 7+7",
            (_, 1) => "Fan stand | {} | 16 rows of 16",
            _ => "Lower | {} | 14 rows of 16",
        };
        cells.push(one(
            row,
            column,
            seats.replace("{}", &(101 + n).to_string()),
        ));
    }
    cells
}
/// A smaller bowl, for games of any kind: what each costs is said by its product.
fn arena() -> Vec<Drawn> {
    let mut cells = vec![
        one(0, 0, "Shape: oval"),
        ((4, 2), (4, 8), "ARENA FLOOR".into()),
    ];
    for (n, (row, column)) in ring(2, 0, 8, 12).into_iter().enumerate() {
        cells.push(one(
            row,
            column,
            format!("Balcony | {} | 10 rows of 14", 201 + n),
        ));
    }
    for (n, (row, column)) in ring(3, 1, 6, 10).into_iter().enumerate() {
        let seats = match (row, column) {
            (3 | 8, 4..=7) => "Courtside | {} | 4 rows of 10",
            _ => "Stands | {} | 12 rows of 14",
        };
        cells.push(one(
            row,
            column,
            seats.replace("{}", &(101 + n).to_string()),
        ));
    }
    cells
}
/// A cabin seat by seat. A letter over each column and a number before each row name the
/// seats: 12 A.
fn plane() -> Vec<Drawn> {
    let mut cells = vec![((0, 1), (1, 7), "FRONT".into())];
    for (column, letter) in [(1, "A"), (2, "B"), (3, "C"), (5, "D"), (6, "E"), (7, "F")] {
        cells.push(one(1, column, letter));
        for row in 1..=22 {
            // Two seats on each side in business, and three behind it.
            let tier = match row {
                1..=3 if matches!(letter, "B" | "E") => continue,
                1..=3 => "Business",
                4 | 12 => "Extra legroom",
                _ => "Economy",
            };
            cells.push(one(row + 1, column, tier));
        }
    }
    cells.extend((1..=22).map(|row| one(row + 1, 0, row.to_string())));
    cells
}
/// Coaches one after another, each a block of seats with an aisle.
fn train() -> Vec<Drawn> {
    let mut cells: Vec<Drawn> = vec![((0, 0), (2, 1), "Engine".into())];
    for (coach, seats) in [
        "First class | Coach 1 | 12 rows of 2+1 | Quiet coach",
        "First class | Coach 2 | 12 rows of 2+1",
        "Second class | Coach 3 | 18 rows of 2+2 | Beside the café",
        "Second class | Coach 4 | 18 rows of 2+2",
        "Second class | Coach 5 | 16 rows of 2+2 | Room for bicycles",
    ]
    .into_iter()
    .enumerate()
    {
        cells.push(((0, coach + 1), (2, 1), seats.into()));
    }
    cells
}
/// Ten rows of four, the first of them dearer, and one of five at the back.
fn bus() -> Vec<Drawn> {
    let mut cells: Vec<Drawn> = vec![
        ((0, 0), (1, 2), "Driver".into()),
        ((0, 3), (1, 2), "Door".into()),
    ];
    let places = (1..=10)
        .flat_map(|row| [0, 1, 3, 4].map(|column| (row, column)))
        .chain((0..5).map(|column| (11, column)));
    for (n, (row, column)) in places.enumerate() {
        let tier = if row == 1 { "Front seat" } else { "Seat" };
        cells.push(one(row, column, format!("{tier} | No. {}", n + 1)));
    }
    cells
}
/// A page as its readers see it.
fn website() -> Vec<Drawn> {
    vec![
        ((0, 0), (1, 8), "Menu".into()),
        (
            (1, 0),
            (2, 8),
            "Banner | Top banner | 970 × 250, on every page".into(),
        ),
        ((3, 0), (4, 6), "Article".into()),
        ((3, 6), (2, 2), "Sidebar | Sidebar, top | 300 × 250".into()),
        (
            (5, 6),
            (2, 2),
            "Sidebar | Sidebar, bottom | 300 × 250".into(),
        ),
        ((7, 0), (1, 2), "Sponsor | Footer 1 | Logo and link".into()),
        ((7, 2), (1, 2), "Sponsor | Footer 2 | Logo and link".into()),
        ((7, 4), (1, 2), "Sponsor | Footer 3 | Logo and link".into()),
        ((7, 6), (1, 2), "Sponsor | Footer 4 | Logo and link".into()),
        ((8, 0), (1, 8), "Contacts".into()),
    ]
}
/// A room of desks, the ones by the window along its wall.
fn workspace() -> Vec<Drawn> {
    vec![
        ((0, 0), (1, 6), "Windows".into()),
        ((1, 0), (1, 1), "Window | W1".into()),
        ((1, 1), (1, 1), "Window | W2".into()),
        ((1, 2), (1, 1), "Window | W3".into()),
        ((1, 3), (1, 1), "Window | W4".into()),
        ((1, 4), (2, 2), "Meeting room".into()),
        ((3, 0), (1, 1), "Desk | D1".into()),
        ((3, 1), (1, 1), "Desk | D2".into()),
        ((3, 2), (1, 1), "Desk | D3".into()),
        ((3, 3), (1, 1), "Desk | D4".into()),
        ((3, 4), (2, 2), "Kitchen".into()),
        ((4, 0), (1, 1), "Desk | D5".into()),
        ((4, 1), (1, 1), "Desk | D6".into()),
        ((4, 2), (1, 1), "Desk | D7".into()),
        ((4, 3), (1, 1), "Desk | D8 | Standing desk".into()),
        ((5, 0), (1, 6), "Door".into()),
    ]
}
impl SampleMap {
    pub fn cells(&self) -> Vec<Vec<Cell>> {
        let drawn = (self.drawn)();
        let height = drawn
            .iter()
            .map(|((row, _), ..)| row + 1)
            .max()
            .unwrap_or(0);
        let mut rows = vec![Vec::new(); height];
        for ((row, column), _, text) in drawn {
            let line: &mut Vec<Cell> = &mut rows[row];
            if line.len() <= column {
                line.resize(column + 1, Cell::Empty);
            }
            line[column] = super::text(text.into_owned());
        }
        rows
    }
    fn areas(&self, keep: impl Fn(&Area, &str) -> bool) -> Vec<Area> {
        (self.drawn)()
            .into_iter()
            .map(|((row, column), (height, width), text)| {
                (
                    Area {
                        row,
                        column,
                        height,
                        width,
                    },
                    text,
                )
            })
            .filter(|(area, text)| keep(area, text.as_ref()))
            .map(|(area, _)| area)
            .collect()
    }
    pub fn merges(&self) -> Vec<Area> {
        self.areas(|area, _| area.height * area.width > 1)
    }
    pub fn places(&self) -> Vec<Area> {
        self.areas(|_, text| {
            self.names
                .contains(&text.split('|').next().unwrap_or_default().trim())
        })
    }
}
/// A new Products tab with the samples. `symbol` is a token the payment server offers, for
/// the ones priced in a token. Without one (a store made before its payment server is
/// known), those are priced in dollars only, which every token with a USD rate can pay.
/// `placed`: the sample sections are there for them to name.
pub fn products_template(symbol: Option<&str>, placed: bool) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&PRODUCTS)];
    let day = crate::time::now() / 86_400;
    for s in &SAMPLES {
        let ends = !matches!(s.duration, "" | "lifetime");
        let at = s.in_days.map_or(Cell::Empty, |days| {
            Cell::Date((day + days) * 86_400 + 19 * 3600)
        });
        let campaign = !s.goal.is_empty();
        rows.push(row_of(
            &PRODUCTS,
            &[
                ("SKU", text(s.sku)),
                ("Show", Cell::Check(true)),
                ("Title", text(s.title)),
                ("Type", text(s.kind)),
                ("Section", text(if placed { s.section } else { "" })),
                ("Slug", text(s.slug)),
                ("Price", text(sample_price(s.price, symbol))),
                ("Duration", text(s.duration)),
                (
                    if ends { "Seats" } else { "Stock" },
                    s.quantity
                        .parse()
                        .map_or_else(|_| text(s.quantity), Cell::Number),
                ),
                ("Map", text(s.map)),
                ("Hours", text(s.hours)),
                (if campaign { "Until" } else { "Date" }, at),
                ("Goal", text(s.goal)),
                ("Details", text(s.details)),
                ("Tags", text(s.tags)),
                ("Description", text(s.description)),
                ("Images", text(art(s.images))),
                ("Delivery", text(s.delivery)),
                ("Files", text(art(s.files))),
                ("Ask", text(s.ask)),
            ],
        ));
    }
    rows
}
/// A sample price with `TOKEN` as the server's token. Without one, its dollar lines
/// (or the token's amount in dollars, when it has none).
pub(super) fn sample_price(price: &str, symbol: Option<&str>) -> String {
    if let Some(symbol) = symbol {
        return price.replace("TOKEN", symbol);
    }
    let dollars: Vec<&str> = price.lines().filter(|l| !l.contains("TOKEN")).collect();
    if dollars.is_empty() {
        price.replace("TOKEN", "USD")
    } else {
        dollars.join("\n")
    }
}

struct SamplePost {
    id: &'static str,
    section: &'static str,
    chapter: &'static str,
    title: &'static str,
    access: &'static str,
    price: &'static str,
    teaser: &'static str,
    /// Names of [`ART`], or links.
    preview: &'static [&'static str],
    body: &'static str,
    media: &'static [&'static str],
    layout: &'static str,
}
const SAMPLE_POST: SamplePost = SamplePost {
    id: "",
    section: "",
    chapter: "",
    title: "",
    access: "",
    price: "",
    teaser: "",
    preview: &[],
    body: "",
    media: &[],
    layout: "",
};
/// Posts of each sort: a feed, recordings, files and a course.
const SAMPLE_POSTS: [SamplePost; 18] = [
    SamplePost {
        id: "welcome",
        section: "blog",
        title: "Welcome",
        access: "free",
        body: "This post is **free**: everyone reads it. A post can be a line or a long article, written in Markdown.\n\n## What works here\n\n- Headings, **bold**, *italic*, ~~struck~~, <mark>marked</mark> and `code`\n- Lists, tables, quotes and [links](https://example.com)\n- Images, video, audio and files, from Google Drive or any link\n\n> Change this row in the sheet and the post follows within a few minutes.\n\n| Access | Price | Who reads it |\n| --- | --- | --- |\n| free | | Everyone |\n| members | | Subscribers |\n| | 3 USD | Whoever buys the post |\n| members | 3 USD | Both |",
        media: &["post-desk"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "five-sketches",
        section: "blog",
        title: "Five sketches",
        access: "free",
        body: "Layout decides how several pictures are shown: *masonry* here.",
        media: &["sketch-1", "sketch-2", "sketch-3", "sketch-4", "sketch-5"],
        layout: "masonry",
        ..SAMPLE_POST
    },
    SamplePost {
        id: "behind-the-scenes",
        section: "blog",
        title: "Behind the scenes",
        access: "members",
        teaser: "How this month's work was made, step by step.",
        preview: &["campaign-film"],
        body: "Only members read this, for as long as their subscription lasts.\n\n![](1)\n\nAn image can stand anywhere in the text: `![](1)` is the first file of *Media*. What the text doesn't place is shown below it.",
        media: &["service-design", "app-boards", "event-workshop"],
        layout: "slider",
        ..SAMPLE_POST
    },
    SamplePost {
        id: "field-notes",
        section: "blog",
        title: "Field notes, issue 1",
        access: "members",
        price: "3 USD",
        teaser: "A long read, sold by itself. Its Price opens this one post for good.",
        preview: &["photo-desert"],
        body: "## Issue 1\n\nWhoever buys this post keeps it. With *Access* filled in too, either one opens it.\n\n1. Write the post here\n2. Set its *Price*\n3. Pick a *Publish* date",
        media: &["photo-desert"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "morning-light",
        section: "listen",
        title: "Morning light",
        access: "free",
        teaser: "Piano, guitar and strings. A free track: everyone hears all of it.",
        preview: &["cover-dawn"],
        body: "Recorded in one take, early in the morning.",
        media: &["song-dawn.mp3"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "neon-horizon",
        section: "listen",
        title: "Neon horizon",
        access: "membership",
        price: "2 USD",
        teaser: "Twenty seconds for everyone, from its Preview. Buy the track, or be a member and have them all.",
        preview: &["cover-night", "song-night-sample.mp3"],
        body: "The whole track, to play here or to keep.",
        media: &["song-night.mp3"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "paper-boats",
        section: "listen",
        title: "Paper boats",
        access: "free",
        teaser: "A song about letting go. Podcasts and audiobooks look the same: a recording and a cover.",
        preview: &["cover-boats"],
        body: "Voice, one guitar and some clapping.",
        media: &["song-boats.mp3"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "the-paper-boat",
        section: "listen",
        title: "The paper boat",
        access: "free",
        teaser: "A short film, free to watch.",
        preview: &["video-boat.jpg"],
        media: &["video-boat.mp4"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "first-light",
        section: "listen",
        title: "First light",
        access: "membership",
        teaser: "The trailer is a Preview. Members watch the whole film.",
        preview: &["video-hill.jpg", "video-hill-trailer.mp4"],
        body: "Five seconds that took a week to cut out of paper.",
        media: &["video-hill.mp4"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "launch-checklist",
        section: "library",
        title: "Launch checklist",
        access: "free",
        teaser: "One page to go through on the day you open. A PDF opens in the browser.",
        preview: &["resource-checklist"],
        media: &["checklist.pdf"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "icon-pack",
        section: "library",
        title: "Icon pack",
        access: "free",
        teaser: "Three pictures to use as you like. An archive is downloaded.",
        preview: &["resource-archive"],
        media: &["icons.zip"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "markdown-guide",
        section: "library",
        title: "How to write Markdown",
        access: "free",
        teaser: "A useful page elsewhere: a link among the Media.",
        preview: &["resource-link"],
        media: &["https://www.markdownguide.org/basic-syntax/"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "wallpapers",
        section: "library",
        title: "Wallpaper set",
        price: "4 USD",
        teaser: "A paid file stands beside the free ones. Its buyers download it here.",
        preview: &["photo-aurora"],
        media: &["photo-aurora", "photo-sea", "icons.zip"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "lesson-1",
        section: "course",
        chapter: "Before you start",
        title: "What you need",
        access: "free",
        teaser: "A camera of any kind, and an hour.",
        preview: &["lesson-start"],
        body: "A phone is enough. What matters is that you carry it with you.\n\n## This week\n\nTake one picture a day of the same thing.",
        ..SAMPLE_POST
    },
    SamplePost {
        id: "lesson-2",
        section: "course",
        chapter: "Before you start",
        title: "How to look",
        access: "free",
        teaser: "See the light first and the thing second.",
        preview: &["lesson-light"],
        body: "Stand still for a minute before you take the picture.\n\n1. Where does the light come from?\n2. What is in its way?\n3. What happens when you turn around?",
        media: &["lesson-light"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "lesson-3",
        section: "course",
        chapter: "The picture",
        title: "The frame",
        access: "photo-course",
        teaser: "Thirds, edges, and what to leave out.",
        preview: &["lesson-frame"],
        body: "Divide the picture into thirds, and put what matters where the lines cross.\n\n![](1)\n\nThen look at the edges: whatever touches them pulls the eye away.",
        media: &["lesson-frame"],
        ..SAMPLE_POST
    },
    SamplePost {
        id: "lesson-4",
        section: "course",
        chapter: "The picture",
        title: "Light through the day",
        access: "photo-course",
        teaser: "Morning, noon and the hour before dark.",
        preview: &["photo-sea"],
        body: "The same place, three times.\n\nLow light has a direction and long shadows. High light is flat: use it for colour.",
        media: &["photo-mountains", "photo-desert", "photo-city"],
        layout: "grid",
        ..SAMPLE_POST
    },
    SamplePost {
        id: "lesson-5",
        section: "course",
        chapter: "After it",
        title: "Choosing the one",
        access: "photo-course",
        teaser: "How to go from two hundred frames to one.",
        preview: &["app-search"],
        body: "Go through them three times: throw away, keep, choose. Sleep between the second and the third.\n\n> A picture that needs a word of explanation isn't the one.",
        ..SAMPLE_POST
    },
];
/// The section whose samples stand in any store, with sections or without.
const SAMPLE_FEED: &str = "blog";
/// A new Posts tab, published at `now`, and a draft. `members`: the store sells a
/// subscription, for the posts that are for members. `placed`: the sample sections and
/// products are there for the posts to name; without them only the feed's are.
pub fn posts_template(now: i64, members: bool, placed: bool) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&POSTS)];
    let samples = SAMPLE_POSTS
        .iter()
        .filter(|p| placed || p.section == SAMPLE_FEED)
        .filter(|p| members || p.access != MEMBERS || !p.price.is_empty());
    for (minutes, p) in (0..).zip(samples) {
        let media = p
            .media
            .iter()
            .map(|name| {
                if name.starts_with("https:") {
                    (*name).to_string()
                } else {
                    art(&[name])
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let access = if !members && p.access == MEMBERS {
            ""
        } else {
            p.access
        };
        rows.push(row_of(
            &POSTS,
            &[
                ("ID", text(p.id)),
                ("Publish", Cell::Date(now - minutes * 60)),
                ("Section", text(if placed { p.section } else { "" })),
                ("Chapter", text(p.chapter)),
                ("Title", text(p.title)),
                ("Access", text(access)),
                ("Price", text(p.price)),
                ("Teaser", text(p.teaser)),
                ("Preview", text(art(p.preview))),
                ("Body", text(p.body)),
                ("Media", text(media)),
                ("Layout", text(p.layout)),
            ],
        ));
    }
    rows.push(row_of(
        &POSTS,
        &[
            ("ID", text("draft")),
            ("Title", text("A draft")),
            (
                "Body",
                text("No Publish date, so nobody sees this. Give it one to publish."),
            ),
        ],
    ));
    rows
}
/// A new Tokens tab: every token the payment server offers, one row per network. A dollar
/// stablecoin is worth a dollar, which its merchant may change; Stor fills in the rate of
/// any other whose CoinGecko ID is known, and keeps it up to date.
pub fn tokens_template(assets: &[serde_json::Value]) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&TOKENS)];
    for asset in assets {
        let symbol = asset["symbol"].as_str().unwrap_or_default();
        let dollar = ["USDC", "USDT", "DAI"].contains(&symbol.to_ascii_uppercase().as_str());
        rows.push(row_of(
            &TOKENS,
            &[
                ("Token", text(symbol)),
                (
                    "Network",
                    text(asset["network"].as_str().unwrap_or_default()),
                ),
                ("Asset", text(asset["id"].as_str().unwrap_or_default())),
                ("CoinGecko", text(coingecko(symbol))),
                (
                    "USD rate",
                    if dollar {
                        Cell::Number(1.0)
                    } else {
                        Cell::Empty
                    },
                ),
            ],
        ));
    }
    rows
}
/// CoinGecko's ID of common tokens that aren't dollars. Others are left for the merchant.
fn coingecko(symbol: &str) -> &'static str {
    match symbol.to_ascii_uppercase().as_str() {
        "ETH" => "ethereum",
        "WETH" => "weth",
        "POL" | "MATIC" => "polygon-ecosystem-token",
        "BNB" => "binancecoin",
        "WBTC" => "wrapped-bitcoin",
        "ARB" => "arbitrum",
        "OP" => "optimism",
        "EURC" => "euro-coin",
        _ => "",
    }
}
/// What each tab is for, as the Store tab explains it.
const GUIDE: [(&str, &str, &str); 11] = [
    (
        "Store",
        "You",
        "This page: the store's name, look and front page. STATUS says how it is doing.",
    ),
    (
        "Sections",
        "You",
        "The pages of the store, one row each, with an address and a View. The samples show every View: keep those you need, untick or delete the rest. Without the tab, each Type gets a page.",
    ),
    (
        "Products",
        "You",
        "What you sell, one row each. Grey columns are Stor's: what is sold, what is left, and what to fix.",
    ),
    (
        "Hall, Stadium, Plane and other maps",
        "You",
        "Examples of maps: Hall, Stadium, Arena, Plane, Train, Bus, Website, Workspace. What stands in a grid is chosen by its place, and a cell like Lower | 101 | 14 rows of 20 is a whole block of seats. Copy one and draw your own, name it in a product's Map, and delete those you don't need.",
    ),
    (
        "Posts",
        "You",
        "What you publish: articles, music, video, files, lessons. Free, for subscribers, or sold one by one. Delete the tab if you have none.",
    ),
    (
        "Payments",
        "You",
        "Where the money goes: URL and KEY from Payroof Wallet.",
    ),
    (
        "Codes",
        "You",
        "Optional: a tab you add (Code, SKU, Order) when each buyer must get a code of their own.",
    ),
    (
        "Orders",
        "Stor",
        "Every sale, one row per product. Anything but delivered in Status needs you.",
    ),
    (
        "Access",
        "Stor and you",
        "Who holds what. Tick Revoked to take access away, change Until to extend it, add a row to give it.",
    ),
    ("Stats", "Stor", "Charts of the Orders."),
    (
        "Tokens",
        "Stor and you",
        "The tokens you accept and their dollar rates. Delete a row to stop taking one.",
    ),
];
/// A Store tab: the settings with what each does, and beside them what the other tabs are
/// for.
pub fn store_template(metadata: &Metadata) -> Vec<Vec<Cell>> {
    let style = format!("{} {}", metadata.theme, metadata.style);
    let settings = [
        (
            "STATUS",
            "Starting…",
            "Written by Stor: Live, or the first thing to fix. Products and Posts say more in each row.",
        ),
        (
            "Title",
            metadata.title.as_str(),
            "The store's name. Required.",
        ),
        (
            "Description",
            metadata.description.as_str(),
            "Shown under the name.",
        ),
        (
            "Website",
            metadata.website.as_deref().unwrap_or_default(),
            "Optional https:// link to your site.",
        ),
        (
            "Home",
            metadata.home.as_str(),
            "The front page: a name from the Sections tab. Empty: the first of them.",
        ),
        (
            "Style",
            style.trim(),
            "The theme, then optional CSS. light or dark fixes it, auto follows each visitor. E.g. dark .store { --store-accent: #c2410c; }",
        ),
    ];
    let mut rows = vec![header(&STORE)];
    rows.extend(
        settings
            .iter()
            .map(|(name, value, note)| vec![text(*name), text(*value), text(*note)]),
    );
    let mut guide = vec![["Tab", "Who writes", "What it is for"].map(|t| Cell::Header(t.into()))];
    guide.extend(GUIDE.map(|(tab, who, what)| [text(tab), text(who), text(what)]));
    for (at, cells) in guide.into_iter().enumerate() {
        if rows.len() <= at {
            rows.push(Vec::new());
        }
        rows[at].resize(GUIDE_COLUMN, Cell::Empty);
        rows[at].extend(cells);
    }
    rows
}
/// Where the guide stands in the Store tab, one column clear of the settings.
pub const GUIDE_COLUMN: usize = SETTINGS.len() + 1;
/// A new store's presentation, to begin with.
pub fn sample_metadata(store: &str) -> Metadata {
    Metadata {
        description: "A sample store with a page of every kind: open the menu beside its name to see them all.".into(),
        ..Metadata::new(store)
    }
}
/// A new Payments tab: the payment server's URL and KEY, from the Wallet.
pub fn payments_template(url: &str, key: &str) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&PAYMENTS)];
    rows.extend(
        [
            (
                "URL",
                url,
                "Where payments are made: the address of your Payroof server. Payroof Wallet → Project → Stores → Connect store gives it.",
            ),
            (
                "KEY",
                key,
                "Lets Stor create a payment address for each order. It can't move funds. From the same place as URL.",
            ),
            (
                "ADDRESS",
                "product",
                "Where buyers pay. product: every product has one address of its own, so many small payments are collected at once and cost one network fee. order: a new address for each order, which keeps buyers apart but costs a fee for each. A product may say otherwise in its Address.",
            ),
            (
                "EVENTS",
                "",
                "Optional. An HTTPS address of your own that Stor tells when an order is paid, paid late, needs your review or got a payment to refund (signed JSON).",
            ),
            ("EVENTS SECRET", "", EVENTS_SECRET_NOTE),
        ]
        .map(|(name, value, note)| vec![text(name), text(value), text(note)]),
    );
    rows
}
/// What the EVENTS SECRET row says of itself.
pub const EVENTS_SECRET_NOTE: &str = "Signs the events (HMAC-SHA256). Stor fills it in when EVENTS is set; clear it to get a new one.";
/// The tabs a merchant may make by hand instead, as Stor would fill them: named by
/// file, since an imported CSV becomes a tab of that name. Tokens has its header only.
/// Stor lists the payment server's tokens in it. Payments' URL and KEY are left empty.
pub const SAMPLE_TABLES: [&str; 17] = [
    "Store",
    "Sections",
    "Products",
    "Posts",
    "Payments",
    "Orders",
    "Access",
    "Tokens",
    "Codes",
    "Hall",
    "Stadium",
    "Arena",
    "Plane",
    "Train",
    "Bus",
    "Website",
    "Workspace",
];
pub fn sample_table(name: &str) -> Option<Vec<Vec<Cell>>> {
    Some(match name {
        "Store" => store_template(&sample_metadata("My store")),
        "Sections" => sections_template(),
        "Products" => products_template(None, true),
        "Posts" => posts_template(crate::time::now(), true, true),
        "Payments" => payments_template("", ""),
        "Orders" => empty_template(&ORDERS),
        "Access" => empty_template(&ACCESS),
        "Tokens" => empty_template(&TOKENS),
        "Codes" => empty_template(&CODES),
        name => SAMPLE_MAPS.iter().find(|m| m.title == name)?.cells(),
    })
}
/// Cells as the text a source reads back.
pub fn render(rows: &[Vec<Cell>]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|cell| match cell {
                    Cell::Header(s) | Cell::Text(s) | Cell::Formula(s) => s.clone(),
                    Cell::Number(n) => n.to_string(),
                    // As a sheet reads a date typed in.
                    Cell::Date(t) => chrono::DateTime::from_timestamp(*t, 0)
                        .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_default(),
                    Cell::Check(b) => b.to_string(),
                    Cell::Empty => String::new(),
                })
                .collect()
        })
        .collect()
}
/// Rows as CSV, which Google Sheets imports with formulas as formulas.
pub fn csv(rows: &[Vec<Cell>]) -> anyhow::Result<String> {
    let mut out = csv::Writer::from_writer(Vec::new());
    // A record has as many fields as the others: the rows of a map differ in length.
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for mut row in render(rows) {
        row.resize(width, String::new());
        out.write_record(&row)?;
    }
    Ok(String::from_utf8(out.into_inner()?)?)
}
