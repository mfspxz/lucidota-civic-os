//! Civic OS follow-up 11 — the rendered skin (mission §38's
//! open product item: "there is no rendered diorama skin;
//! nobody can *look* at Cute City yet").
//!
//! A skin is a presentation of a projection, one layer
//! further out than `civic-project` itself. Where a
//! projection turns committed state into a value, the skin
//! turns that value into a page a person can look at. It
//! adds no access of its own:
//!
//! - The crate's only dependency is `civic-project`. It
//!   never sees a read handle, a store, or a chain — its
//!   inputs are the two snapshot values a projection
//!   already produced, [`CommunityView`] and
//!   [`RadioStream`], taken by reference.
//! - Rendering is a pure function of those values: the
//!   same snapshot renders to the same page, byte for
//!   byte, on every run. Names that appear inside the
//!   snapshot (a place named by an event, a project named
//!   by a work order) are resolved against the snapshot
//!   itself — the skin holds no second source of facts.
//! - The page is static and self-contained: inline style,
//!   no scripts, no forms, no external references, and no
//!   links except in-page fragment anchors. It carries no
//!   credential and accepts no input. It is a picture of
//!   committed state, and it says so on its face.
//!
//! Tenant presentation — the nouns that head each section
//! — comes from the snapshot's own vocabulary map, which
//! is tenant data carried through the projection. The
//! skin names no tenant and no world: swap the snapshot
//! and the same code renders a different community.

use civic_project::{CommunityView, RadioStream, StreamEntry};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Escape a snapshot string for HTML text and attribute
/// contexts. Snapshot content is tenant data; rendered
/// raw it could break out of the page's shape (or worse,
/// pose as markup). Every string the snapshot carries
/// passes through here before it reaches the page.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Format an epoch-second instant as `YYYY-MM-DD HH:MM
/// UTC`. The conversion is the civil-from-days algorithm
/// (Howard Hinnant's, public domain); it exists here
/// because a rendered schedule that shows raw epoch
/// seconds is not a schedule a person can read, and the
/// skin takes no date library as a dependency.
fn fmt_time(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (hour, minute) = (tod / 3600, (tod % 3600) / 60);
    // Civil from days: shift the epoch to 0000-03-01 so
    // leap days fall at era ends.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// A short form of a chain identifier for display: the
/// full value stays in the snapshot; the page shows
/// enough to recognise it by.
fn short(id: &str) -> String {
    if id.len() > 16 {
        format!("{}…", &id[..16])
    } else {
        id.to_string()
    }
}

/// The tenant's noun for a vocabulary key, from the
/// snapshot — presentation data, never compiled in.
fn noun<'a>(view: &'a CommunityView, key: &str, fallback: &'a str) -> &'a str {
    view.nouns.get(key).map(String::as_str).unwrap_or(fallback)
}

/// Render one tenant's projected state as a single
/// static HTML page. Pure: reads only the two snapshot
/// values, returns a string the caller owns.
pub fn render_page(view: &CommunityView, stream: &RadioStream) -> String {
    let mut page = String::new();
    let name = esc(&view.display_name);

    let _ = writeln!(
        page,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>{name}</title>\n<style>\n\
         body {{ font-family: system-ui, sans-serif; margin: 2rem auto; max-width: 44rem; \
         padding: 0 1rem; line-height: 1.45; }}\n\
         h1 {{ margin-bottom: 0.2rem; }}\n\
         .meta, footer {{ color: #555; font-size: 0.9rem; }}\n\
         table {{ border-collapse: collapse; width: 100%; }}\n\
         th, td {{ border-bottom: 1px solid #ccc; padding: 0.3rem 0.5rem; text-align: left; }}\n\
         section {{ margin-top: 2rem; }}\n\
         </style>\n</head>\n<body>"
    );

    // ---- Header: whose page this is, and the chain it
    // is a picture of.
    let chain_state = if view.chain.chain_verified {
        "verifies"
    } else {
        "DOES NOT VERIFY"
    };
    let head = view
        .chain
        .head
        .as_deref()
        .map(short)
        .unwrap_or_else(|| "none".to_string());
    let _ = writeln!(
        page,
        "<header>\n<h1>{name}</h1>\n\
         <p class=\"meta\">Tenant {tenant} · a rendered picture of committed state, \
         drawn from a read-only projection · {receipts} tenant receipts · \
         receipt chain {chain_state} · head {head} · view digest {digest}</p>\n\
         <nav><a href=\"#people\">People</a> · <a href=\"#organizations\">Organizations</a> · \
         <a href=\"#projects\">Projects</a> · <a href=\"#board\">Board</a> · \
         <a href=\"#places\">Places</a> · <a href=\"#events\">Events</a> · \
         <a href=\"#pages\">Pages</a> · <a href=\"#radio\">Radio</a> · \
         <a href=\"#conflicts\">Conflicts</a></nav>\n</header>",
        tenant = esc(&view.tenant),
        receipts = view.chain.tenant_receipts,
        digest = esc(&short(&view.digest)),
    );

    // ---- People.
    let _ = writeln!(
        page,
        "<section id=\"people\">\n<h2>{} ({})</h2>\n<ul>",
        esc(noun(view, "person", "People")),
        view.people.len()
    );
    for person in &view.people {
        let _ = writeln!(
            page,
            "<li>{} <span class=\"meta\">({})</span></li>",
            esc(&person.display_name),
            esc(&person.id)
        );
    }
    page.push_str("</ul>\n</section>\n");

    // ---- Organizations, under the tenant's own noun.
    let _ = writeln!(
        page,
        "<section id=\"organizations\">\n<h2>{} ({})</h2>\n<ul>",
        esc(noun(view, "organization", "Organizations")),
        view.organizations.len()
    );
    for org in &view.organizations {
        let _ = writeln!(
            page,
            "<li>{} <span class=\"meta\">({})</span></li>",
            esc(&org.name),
            esc(&org.noun)
        );
    }
    page.push_str("</ul>\n</section>\n");

    // ---- Projects, with their organization named from
    // the snapshot.
    let org_names: BTreeMap<&str, &str> = view
        .organizations
        .iter()
        .map(|o| (o.id.as_str(), o.name.as_str()))
        .collect();
    let _ = writeln!(
        page,
        "<section id=\"projects\">\n<h2>{} ({})</h2>\n<ul>",
        esc(noun(view, "project", "Projects")),
        view.projects.len()
    );
    for project in &view.projects {
        let org = org_names
            .get(project.organization.as_str())
            .copied()
            .unwrap_or(project.organization.as_str());
        let _ = writeln!(
            page,
            "<li>{} <span class=\"meta\">({})</span></li>",
            esc(&project.name),
            esc(org)
        );
    }
    page.push_str("</ul>\n</section>\n");

    // ---- The board: work orders and their states.
    let project_names: BTreeMap<&str, &str> = view
        .projects
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();
    let _ = writeln!(
        page,
        "<section id=\"board\">\n<h2>{} ({})</h2>\n\
         <table>\n<tr><th>Title</th><th>Project</th><th>State</th><th>Posture</th></tr>",
        esc(noun(view, "work_order", "Work Orders")),
        view.work_orders.len()
    );
    for order in &view.work_orders {
        let project = project_names
            .get(order.project.as_str())
            .copied()
            .unwrap_or(order.project.as_str());
        let _ = writeln!(
            page,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&order.title),
            esc(project),
            esc(&order.state),
            esc(&order.sync_state)
        );
    }
    page.push_str("</table>\n</section>\n");

    // ---- Places.
    let place_names: BTreeMap<&str, &str> = view
        .places
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();
    let _ = writeln!(
        page,
        "<section id=\"places\">\n<h2>{} ({})</h2>\n<ul>",
        esc(noun(view, "place", "Places")),
        view.places.len()
    );
    for place in &view.places {
        let _ = writeln!(page, "<li>{}</li>", esc(&place.name));
    }
    page.push_str("</ul>\n</section>\n");

    // ---- Events, with scheduled starts a person can
    // read.
    let _ = writeln!(
        page,
        "<section id=\"events\">\n<h2>{} ({})</h2>\n<ul>",
        esc(noun(view, "event", "Events")),
        view.events.len()
    );
    for event in &view.events {
        let place = event
            .place
            .as_deref()
            .map(|id| place_names.get(id).copied().unwrap_or(id))
            .unwrap_or("no place named");
        let starts: Vec<String> = event
            .schedule_first_starts
            .iter()
            .map(|s| fmt_time(*s))
            .collect();
        let _ = writeln!(
            page,
            "<li>{} <span class=\"meta\">at {} · {}</span></li>",
            esc(&event.title),
            esc(place),
            esc(&starts.join(", "))
        );
    }
    page.push_str("</ul>\n</section>\n");

    // ---- Published pages and announcements: the
    // bodies, as the projection served them.
    let people_names: BTreeMap<&str, &str> = view
        .people
        .iter()
        .map(|p| (p.id.as_str(), p.display_name.as_str()))
        .collect();
    let _ = writeln!(
        page,
        "<section id=\"pages\">\n<h2>Pages ({})</h2>",
        view.published_documents.len()
    );
    for doc in &view.published_documents {
        let author = people_names
            .get(doc.author.as_str())
            .copied()
            .unwrap_or(doc.author.as_str());
        let _ = writeln!(
            page,
            "<article>\n<h3>{}</h3>\n<p class=\"meta\">{} · by {}</p>",
            esc(&doc.title),
            esc(&doc.kind),
            esc(author)
        );
        for section in &doc.sections {
            if !section.heading.is_empty() {
                let _ = writeln!(page, "<h4>{}</h4>", esc(&section.heading));
            }
            let _ = writeln!(page, "<p>{}</p>", esc(&section.body));
        }
        page.push_str("</article>\n");
    }
    page.push_str("</section>\n");

    // ---- Radio: the curated stream, now / recent /
    // up next.
    let _ = writeln!(
        page,
        "<section id=\"radio\">\n<h2>Radio</h2>\n<p class=\"meta\">Curating: {}</p>",
        esc(&stream.kinds.join(", "))
    );
    let render_entry = |entry: &StreamEntry| -> String {
        match entry {
            StreamEntry::Document { title, kind, .. } => {
                format!("{} <span class=\"meta\">({})</span>", esc(title), esc(kind))
            }
            StreamEntry::Event {
                title,
                place,
                next_start,
                ..
            } => {
                let place = place
                    .as_deref()
                    .map(|id| place_names.get(id).copied().unwrap_or(id))
                    .unwrap_or("no place named");
                format!(
                    "{} <span class=\"meta\">at {} · {}</span>",
                    esc(title),
                    esc(place),
                    fmt_time(*next_start)
                )
            }
        }
    };
    match &stream.now {
        Some(entry) => {
            let _ = writeln!(page, "<p>Now: {}</p>", render_entry(entry));
        }
        None => page.push_str("<p>Now: silence — nothing published to the stream.</p>\n"),
    }
    if !stream.recent.is_empty() {
        page.push_str("<p>Recent:</p>\n<ul>\n");
        for entry in &stream.recent {
            let _ = writeln!(page, "<li>{}</li>", render_entry(entry));
        }
        page.push_str("</ul>\n");
    }
    if !stream.up_next.is_empty() {
        page.push_str("<p>Up next:</p>\n<ul>\n");
        for entry in &stream.up_next {
            let _ = writeln!(page, "<li>{}</li>", render_entry(entry));
        }
        page.push_str("</ul>\n");
    }
    page.push_str("</section>\n");

    // ---- Conflicts: rendered, never summarised away —
    // the section stands even when the answer is none.
    let _ = writeln!(
        page,
        "<section id=\"conflicts\">\n<h2>Conflicts ({})</h2>",
        view.conflicts.len()
    );
    if view.conflicts.is_empty() {
        page.push_str("<p>No preserved conflicts.</p>\n");
    } else {
        page.push_str("<ul>\n");
        for conflict in &view.conflicts {
            let _ = writeln!(
                page,
                "<li>{} {} — {} <span class=\"meta\">(from {}, local revision {}, \
                 posture {})</span></li>",
                esc(&conflict.entity_kind),
                esc(&conflict.entity_id),
                esc(&conflict.state),
                esc(&conflict.origin),
                conflict.local_revision,
                esc(&conflict.entity_sync_state)
            );
        }
        page.push_str("</ul>\n");
    }
    page.push_str("</section>\n");

    // ---- Footer: what this page is, on its face.
    let _ = writeln!(
        page,
        "<footer>\n<p>Rendered by the civic skin from a read-only projection. \
         This page is a picture of committed state: it carries no key, \
         accepts no input, and changes nothing.</p>\n</footer>\n</body>\n</html>"
    );
    page
}
