//! Markdown rendering shared by the blog and docs, run once at startup.

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use std::collections::HashSet;

/// Renders repository Markdown. Raw HTML becomes text, and every heading gets
/// an `id` made the way GitHub makes them, so `#section` links work in both places.
pub(crate) fn render(markdown: &str) -> String {
    let mut events: Vec<Event> = Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES)
        .map(|event| match event {
            Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
            other => other,
        })
        .collect();
    let mut used = HashSet::new();
    let mut open = None;
    let mut text = String::new();
    for index in 0..events.len() {
        match &events[index] {
            Event::Start(Tag::Heading { .. }) => {
                open = Some(index);
                text.clear();
            }
            Event::Text(part) | Event::Code(part) if open.is_some() => text.push_str(part),
            Event::SoftBreak | Event::HardBreak if open.is_some() => text.push(' '),
            Event::End(TagEnd::Heading(_)) => {
                let anchor = unique(slug(&text), &mut used);
                if let Some(Event::Start(Tag::Heading { id, .. })) = open.take().map(|start| &mut events[start]) {
                    *id = Some(CowStr::from(anchor));
                }
            }
            _ => {}
        }
    }
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, events.into_iter());
    body
}

/// Lowercase, spaces to hyphens, punctuation dropped.
fn slug(text: &str) -> String {
    let slug: String = text
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect();
    if slug.is_empty() { "section".into() } else { slug }
}

/// Repeated headings get `-1`, `-2` and so on.
fn unique(slug: String, used: &mut HashSet<String>) -> String {
    let mut anchor = slug.clone();
    let mut count = 0;
    while !used.insert(anchor.clone()) {
        count += 1;
        anchor = format!("{slug}-{count}");
    }
    anchor
}

/// Panics on a `#section` link, in a page or between pages, that matches no heading.
#[cfg(test)]
pub(crate) fn assert_fragments_resolve<'a>(pages: impl Iterator<Item = (&'a str, &'a str)>) {
    let pages: std::collections::HashMap<_, _> = pages.collect();
    let mut missing = Vec::new();
    for (path, body) in &pages {
        for link in body.split("href=\"").skip(1).filter_map(|rest| rest.split('"').next()) {
            let Some((target, fragment)) = link.split_once('#') else { continue };
            let target = if target.is_empty() { path } else { target };
            if pages.get(target).is_some_and(|body| !body.contains(&format!("id=\"{fragment}\""))) {
                missing.push(format!("{path} -> {link}"));
            }
        }
    }
    assert!(missing.is_empty(), "links to missing sections: {missing:#?}");
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn headings_get_github_style_ids() {
        let body = render("## 2. Run `SELECT 1`, then **stop**\n\n## FAQ\n\n## FAQ\n\n### FAQ 1\n\n## FAQ\n\n## ?\n");
        assert!(body.contains("<h2 id=\"2-run-select-1-then-stop\">2. Run <code>SELECT 1</code>"));
        assert!(body.contains("<h2 id=\"faq\">"));
        assert!(body.contains("<h2 id=\"faq-1\">"));
        assert!(body.contains("<h3 id=\"faq-1-1\">"));
        assert!(body.contains("<h2 id=\"faq-2\">"));
        assert!(body.contains("<h2 id=\"section\">"));
    }

    #[test]
    fn raw_html_stays_text() {
        let body = render("## <b>Bold</b>\n\n<script>alert(1)</script>\n");
        assert!(!body.contains("<b>") && !body.contains("<script>"));
    }
}
