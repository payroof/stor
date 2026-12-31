//! Maps: a tab that draws the places a product is sold by, cell by cell. Seats in a hall,
//! ads on a page, hours of a week: whatever stands in a grid. Stor knows none of them. A
//! cell that says a price, or a name from the product's Price, is a place; any other text
//! is a label (STAGE, Row A, Monday), and an empty cell is a gap. Merged cells are one.
//!
//! A hall too large to draw seat by seat is drawn block by block: `Lower | 101 | 14 rows of
//! 20` is one cell, and 280 seats. `rows of 3+3` has an aisle. With `Shape: oval` in a cell,
//! the blocks around the middle of the map are shown as the stands of a stadium.
//!
//! One map serves any number of products: what each name costs is said by the product, and
//! what is sold is counted for each product apart.
use super::*;
use crate::commerce::{
    catalog::{NAME_MAX, NOTE_MAX, PLACES_MAX},
    seats,
};

/// Most labels a map has, the longest one, and most rows from its first to its last.
const LABELS_MAX: usize = 1_000;
const LABEL_MAX: usize = 200;
const HEIGHT_MAX: usize = 300;
/// The longest label that names the row or column it heads, in characters.
const HEAD_MAX: usize = 24;

/// What a place costs.
#[derive(Clone, Debug, PartialEq)]
pub enum Deal {
    /// One of the product's offers, by index.
    Offer(usize),
    /// A price of its own.
    Own(Vec<Price>),
}
#[derive(Clone, Debug)]
pub struct Spot {
    /// Where it stands, from the map's first row and column.
    pub area: Area,
    pub name: String,
    pub note: String,
    pub deal: Deal,
}
/// Rows of seats drawn as one cell.
#[derive(Clone, Debug)]
pub struct Stand {
    /// Where it stands and what it is called, like a place.
    pub spot: Spot,
    pub rows: u32,
    /// The seats of a row, by the aisles between them.
    pub groups: Vec<u32>,
}
#[derive(Clone, Debug)]
pub struct Label {
    pub area: Area,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct Map {
    pub height: usize,
    pub width: usize,
    pub labels: Vec<Label>,
    pub places: Vec<Spot>,
    pub stands: Vec<Stand>,
    /// It is shown as an oval: the rows and columns around the middle as rings.
    pub oval: bool,
}

/// `14 rows of 20`, `16 rows of 2+2`: the rows, and the seats of each by the aisles between.
fn seating(text: &str) -> anyhow::Result<Option<(u32, Vec<u32>)>> {
    let Some((rows, seats)) = text
        .split_once(" rows of ")
        .or_else(|| text.split_once(" row of "))
    else {
        return Ok(None);
    };
    let number = |s: &str| s.trim().parse::<u32>().ok().filter(|n| *n > 0);
    let (Some(rows), Some(groups)) = (
        number(rows),
        seats.split('+').map(number).collect::<Option<Vec<_>>>(),
    ) else {
        return Ok(None);
    };
    let wide = groups.iter().try_fold(0u32, |sum, n| sum.checked_add(*n));
    anyhow::ensure!(
        rows <= seats::ROWS_MAX && wide.is_some_and(|wide| wide <= seats::SEATS_MAX),
        "a block has at most {} rows of {} seats",
        seats::ROWS_MAX,
        seats::SEATS_MAX
    );
    Ok(Some((rows, groups)))
}
/// `Shape: oval`: how the whole map is shown. None: the cell says something else.
fn shape(text: &str) -> anyhow::Result<Option<bool>> {
    let Some((name, value)) = text.split_once(':') else {
        return Ok(None);
    };
    if !same(name.trim(), "Shape") {
        return Ok(None);
    }
    match value.trim().to_ascii_lowercase().as_str() {
        "oval" => Ok(Some(true)),
        "grid" => Ok(Some(false)),
        _ => anyhow::bail!("Shape is oval or grid"),
    }
}

/// What a cell says when it is a place: its price, and the words beside it.
fn place(
    cell: &str,
    offers: &[Offer],
    units: &[&str],
) -> anyhow::Result<Option<(Deal, Vec<String>)>> {
    let parts: Vec<&str> = cell
        .split(['\n', '|'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let deal = |part: &str| {
        if let Some(at) = offers
            .iter()
            .position(|o| same(if o.name.is_empty() { "*" } else { &o.name }, part))
        {
            return Some(Deal::Offer(at));
        }
        // "10 am" is an hour, not a price: only a unit the store knows makes one.
        catalog::prices(part)
            .ok()
            .filter(|prices| {
                prices
                    .iter()
                    .all(|p| units.iter().any(|unit| p.unit.eq_ignore_ascii_case(unit)))
            })
            .map(Deal::Own)
    };
    let Some((at, found)) = parts
        .iter()
        .enumerate()
        .find_map(|(at, part)| Some((at, deal(part)?)))
    else {
        return Ok(None);
    };
    let words: Vec<String> = parts
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != at)
        .map(|(_, part)| part.to_string())
        .collect();
    let long = |s: &str, most: usize| s.chars().count() > most;
    anyhow::ensure!(
        !words.first().is_some_and(|name| long(name, NAME_MAX)),
        "the name of a place is longer than {NAME_MAX} characters"
    );
    anyhow::ensure!(
        !long(&words.get(1..).unwrap_or_default().join(" · "), NOTE_MAX),
        "what is said of a place is longer than {NOTE_MAX} characters"
    );
    Ok(Some((found, words)))
}

/// A tab read as the map of a product with these offers. `units` are what a price in a cell
/// may be in: USD and the store's tokens.
///
/// A place is called what its cell says beside the price. Else by where it stands: the
/// label its row starts with and its number there (`A` and the 5th place: `A5`), or, when
/// a row of labels heads the columns, both labels (`10:00 Mon`).
pub fn map(tab: &Tab, offers: &[Offer], units: &[&str]) -> anyhow::Result<Map> {
    // The cells that say something, merged ones whole.
    let mut cells: Vec<(Area, &str)> = Vec::new();
    for (row, line) in tab.rows.iter().enumerate() {
        for (column, text) in line.iter().enumerate() {
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            let area = tab
                .merges
                .iter()
                .find(|m| (m.row, m.column) == (row, column))
                .copied()
                .unwrap_or(Area {
                    row,
                    column,
                    height: 1,
                    width: 1,
                });
            cells.push((area, text));
        }
    }
    let at = |area: &Area| format!("{}{}", super::template::letter(area.column), area.row + 1);
    let (mut labels, mut found, mut stands) = (Vec::new(), Vec::new(), Vec::<Stand>::new());
    let mut oval = false;
    for (area, text) in cells {
        if let Some(said) = shape(text).map_err(|e| anyhow::anyhow!("cell {}: {e}", at(&area)))? {
            oval = said;
            continue;
        }
        match place(text, offers, units).map_err(|e| anyhow::anyhow!("cell {}: {e}", at(&area)))? {
            Some((deal, mut words)) => {
                let mut seated = None;
                for (n, word) in words.iter().enumerate() {
                    if let Some(rows) =
                        seating(word).map_err(|e| anyhow::anyhow!("cell {}: {e}", at(&area)))?
                    {
                        seated = Some((n, rows));
                        break;
                    }
                }
                let Some((n, (rows, groups))) = seated else {
                    found.push((area, deal, words));
                    continue;
                };
                words.remove(n);
                anyhow::ensure!(
                    !words.is_empty(),
                    "cell {}: a block of seats needs a name, like {} | 101 | {text}",
                    at(&area),
                    offers.first().map_or("20 USD", |o| o.name.as_str())
                );
                stands.push(Stand {
                    spot: Spot {
                        area,
                        name: words.remove(0),
                        note: words.join(" · "),
                        deal,
                    },
                    rows,
                    groups,
                });
            }
            None => labels.push(Label {
                area,
                text: text.chars().take(LABEL_MAX).collect(),
            }),
        }
    }
    anyhow::ensure!(
        !found.is_empty() || !stands.is_empty(),
        "no cell says a price{}",
        match offers.iter().find(|o| !o.name.is_empty()) {
            Some(offer) => format!(", or a name from Price like {}", offer.name),
            None => ", or * for the product's Price".into(),
        }
    );
    anyhow::ensure!(
        found.len() + stands.len() <= PLACES_MAX,
        "more than {PLACES_MAX} places. Draw blocks of seats, like Lower | 101 | 14 rows of 20"
    );
    let seated: u64 = stands
        .iter()
        .map(|s| u64::from(s.rows) * u64::from(s.groups.iter().sum::<u32>()))
        .sum();
    anyhow::ensure!(
        seated <= seats::ALL_MAX,
        "more than {} seats in its blocks",
        seats::ALL_MAX
    );
    anyhow::ensure!(labels.len() <= LABELS_MAX, "more than {LABELS_MAX} labels");
    let head = |label: &&Label| label.text.chars().count() <= HEAD_MAX;
    let over = |label: &Label, column: usize| {
        (label.area.column..label.area.column + label.area.width).contains(&column)
    };
    let rows: std::collections::BTreeSet<usize> = found.iter().map(|(a, ..)| a.row).collect();
    // The first row of nothing but labels, two or more of them over columns of places.
    let columns: std::collections::BTreeSet<usize> = found.iter().map(|(a, ..)| a.column).collect();
    let heading = labels
        .iter()
        .map(|l| l.area.row)
        .filter(|row| !rows.contains(row))
        .find(|row| {
            labels
                .iter()
                .filter(head)
                .filter(|l| l.area.row == *row && columns.iter().any(|c| over(l, *c)))
                .count()
                > 1
        });
    let mut places: Vec<Spot> = Vec::with_capacity(found.len());
    let mut codes = std::collections::HashMap::new();
    let mut number = (usize::MAX, 0);
    for (area, deal, mut words) in found {
        // A place with a name of its own (a box beside the rows) takes no number.
        if number.0 != area.row {
            number = (area.row, 0);
        }
        number.1 += usize::from(words.is_empty());
        let name = if words.is_empty() {
            let row = labels
                .iter()
                .filter(head)
                .find(|l| (l.area.row..l.area.row + l.area.height).contains(&area.row));
            let column = heading.and_then(|heading| {
                labels
                    .iter()
                    .filter(head)
                    .find(|l| l.area.row == heading && heading < area.row && over(l, area.column))
            });
            match (row, column) {
                (Some(row), Some(column)) => format!("{} {}", row.text, column.text),
                (Some(row), None) if row.text.ends_with(|c: char| c.is_ascii_digit()) => {
                    format!("{}-{}", row.text, number.1)
                }
                (Some(row), None) => format!("{}{}", row.text, number.1),
                (None, Some(column)) => format!("{} {}", column.text, area.row + 1),
                (None, None) => format!("{}-{}", area.row + 1, number.1),
            }
        } else {
            words.remove(0)
        };
        // Names that make one SKU are one name.
        if let Some(first) = codes.insert(catalog::choice_sku("", &name).to_lowercase(), at(&area))
        {
            anyhow::bail!(
                "cells {first} and {} are both called {name}. Write a name beside the price: {name} left | 25 USD",
                at(&area)
            );
        }
        places.push(Spot {
            area,
            name,
            note: words.join(" · "),
            deal,
        });
    }
    // Only what is drawn: the empty margins go.
    let mut blocks = std::collections::HashMap::new();
    for stand in &stands {
        let (name, here) = (&stand.spot.name, at(&stand.spot.area));
        if let Some(first) = blocks.insert(seats::code(name).to_lowercase(), here.clone()) {
            anyhow::bail!("cells {first} and {here} are both the block {name}");
        }
    }
    // `101.5.12` is a seat of the block 101, so no place beside it is called that.
    if let Some(place) = places.iter().find(|p| {
        seats::parse(&catalog::choice_sku("", &p.name))
            .is_some_and(|seat| blocks.contains_key(&seat.block.to_lowercase()))
    }) {
        anyhow::bail!(
            "cell {} is called {}, like a seat of a block. Give it another name",
            at(&place.area),
            place.name
        );
    }
    let areas = || {
        places
            .iter()
            .chain(stands.iter().map(|s| &s.spot))
            .map(|p| p.area)
            .chain(labels.iter().map(|l| l.area))
    };
    let (top, left) = (
        areas().map(|a| a.row).min().unwrap_or(0),
        areas().map(|a| a.column).min().unwrap_or(0),
    );
    let (height, width) = (
        areas().map(|a| a.row + a.height).max().unwrap_or(0) - top,
        areas().map(|a| a.column + a.width).max().unwrap_or(0) - left,
    );
    anyhow::ensure!(
        height <= HEIGHT_MAX && width <= COLUMNS,
        "it is larger than {HEIGHT_MAX} rows and {COLUMNS} columns"
    );
    for area in places
        .iter_mut()
        .chain(stands.iter_mut().map(|s| &mut s.spot))
        .map(|p| &mut p.area)
        .chain(labels.iter_mut().map(|l| &mut l.area))
    {
        area.row -= top;
        area.column -= left;
    }
    Ok(Map {
        height,
        width,
        labels,
        places,
        stands,
        oval,
    })
}
/// The tab of this title, whatever its case.
pub fn titled<'a>(tabs: &'a [Tab], title: &str) -> Option<&'a Tab> {
    tabs.iter().find(|t| same(t.title.trim(), title.trim()))
}
