//! About and Contact. Search engines and AI assistants read these pages to check that a
//! real business stands behind the product before recommending it, so replace every
//! bracketed placeholder with concrete, true details before launch. Sections about
//! accounts and payments appear only when their Cargo feature is enabled.

use super::SITE_NAME;
use super::legal::{COMPANY, CONTACT_EMAIL};
use maud::{Markup, html};

/// The person or team behind the product, named on the About page and in structured data.
pub const FOUNDER: &str = "Rasul Kireev";
/// Where the business is based, e.g. "Austin, Texas, USA".
pub const LOCATION: &str = "the United States";
const ABOUT: (&str, &str, &str) = (
    "/about",
    "About",
    "Learn who builds and runs this service, why it exists, who it is for and how we treat our customers.",
);
const CONTACT: (&str, &str, &str) = (
    "/contact",
    "Contact",
    "Contact us by email for questions, account help, billing, privacy requests, security reports and partnerships.",
);
const MEDIA_KIT: (&str, &str, &str) =
    ("/media-kit", "Media kit", "Download PGSandbox logos, icons, colours, covers and social images in SVG and PNG.");
/// Public company pages, listed in the sitemap and IndexNow. The waitlist needs accounts.
#[cfg(feature = "auth")]
pub const PAGES: &[(&str, &str, &str)] =
    &[ABOUT, CONTACT, MEDIA_KIT, (crate::waitlist::PATH, super::waitlist::TITLE, super::waitlist::DESCRIPTION)];
#[cfg(feature = "auth")]
pub const PATHS: [&str; 4] = [PAGES[0].0, PAGES[1].0, PAGES[2].0, PAGES[3].0];
#[cfg(not(feature = "auth"))]
pub const PAGES: &[(&str, &str, &str)] = &[ABOUT, CONTACT, MEDIA_KIT];
#[cfg(not(feature = "auth"))]
pub const PATHS: [&str; 3] = [PAGES[0].0, PAGES[1].0, PAGES[2].0];

fn email_link() -> Markup {
    html! { a href={ "mailto:" (CONTACT_EMAIL) } { (CONTACT_EMAIL) } }
}

pub fn about() -> Markup {
    html! {
        section class="page legal" {
            p class="eyebrow" { "About" }
            h1 { "Why " (SITE_NAME) " exists" }
            div class="prose" {
                p {
                    "Coding agents and CI jobs need a real PostgreSQL database to test against, and the one they usually get is shared. "
                    "It carries rows from the last run, it can be broken by the next one, and its password sits in more places every week."
                }
                p {
                    (SITE_NAME) " gives each run its own database instead. You describe the schema and seed data once as a template; "
                    "every run starts from an identical copy and the copy deletes itself within three hours."
                }
                h2 { "Who we are" }
                p {
                    (SITE_NAME) " is built and run by " (FOUNDER) " at " (COMPANY) ", based in " (LOCATION) ". "
                    "We build tools for developers who work with PostgreSQL and with coding agents."
                }
                h2 { "Who it is for" }
                p {
                    "Teams that run tests in CI and people who let coding agents write and run SQL. "
                    "It is for short-lived test data. It is not a place for production or customer data."
                }
                h2 { "How we work" }
                ul {
                    @if cfg!(feature = "stripe") {
                        li { "Clear pricing: cancel any time from the billing page, and email us about refunds." }
                    }
                    li { "Limits are published, not discovered. The current ones are on the " a href="/#limits" { "home page" } "." }
                    @if cfg!(feature = "auth") {
                        li { "Your account is yours: change your details or delete your account from settings whenever you like." }
                    }
                    li { "We collect only the personal data we need and never sell it. See the " a href="/privacy" { "privacy policy" } "." }
                    li { "A real person reads and answers every message." }
                }
                h2 { "Get in touch" }
                p { "Email " (email_link()) " or see the " a href="/contact" { "contact page" } "." }
            }
        }
    }
}

pub fn contact() -> Markup {
    html! {
        section class="page legal" {
            p class="eyebrow" { "Contact" }
            h1 { "Contact " (SITE_NAME) }
            div class="prose" {
                p {
                    (SITE_NAME) " is run by " (COMPANY) " in " (LOCATION) ". The best way to reach us is email: "
                    (email_link()) ". A real person reads every message, and we aim to reply within "
                    "two business days."
                }
                h2 { "What to email us about" }
                ul {
                    li {
                        strong { "Questions. " }
                        "Whether " (SITE_NAME) " fits what you need, how it works, or anything the site does not answer."
                    }
                    @if cfg!(feature = "auth") {
                        li {
                            strong { "Account help. " }
                            "Trouble signing in, verifying your email or using a feature. Write from the address on your "
                            "account so we can find it quickly."
                        }
                    }
                    @if cfg!(feature = "stripe") {
                        li {
                            strong { "Billing and refunds. " }
                            "Questions about a charge, an invoice or a refund. You can manage or cancel your plan yourself "
                            "from the billing page."
                        }
                    }
                    li {
                        strong { "Privacy requests. " }
                        "Access, correct, export or delete your personal data, as described in the "
                        a href="/privacy" { "privacy policy" } "."
                    }
                    li {
                        strong { "Security reports. " }
                        "If you find a vulnerability, email the details privately and we will work with you on a fix "
                        "before anything is disclosed."
                    }
                    li { strong { "Partnerships and press. " } "Integrations, interviews and anything else." }
                }
                h2 { "Policies" }
                p {
                    "The " a href="/terms" { "terms of service" } " and " a href="/privacy" { "privacy policy" }
                    " explain how " (SITE_NAME) " works and how we handle your data."
                }
            }
        }
    }
}

pub fn media_kit(state: &crate::AppState) -> Markup {
    html! {
        section class="page kit" {
            p class="eyebrow" { "Media kit" }
            h1 { (SITE_NAME) " logos, colours and images" }
            p class="lede" { "Everything you need to write about or link to " (SITE_NAME) ". The mark is a database inside a countdown ring, because every database here deletes itself." }
            a class="btn btn-primary btn-lg" href=(state.asset_url("pgsandbox-media.zip")) download { "Download all assets (ZIP)" }
            h2 { "Logos and marks" }
            p { "Use the full logo when space allows and the mark alone when it does not. Keep clear space equal to the thickness of the ring on every side. Do not stretch, rotate, recolour or close the ring." }
            div class="kit-grid kit-pairs" {
                @for (label, file, tone) in [
                    ("Logo on light", "logo-light", "paper"), ("Logo on dark", "logo-dark", "ink"),
                    ("Mark on light", "mark-light", "paper"), ("Mark on dark", "mark-dark", "ink")
                ] {
                    div {
                        div class={ "kit-frame " (tone) } {
                            img src=(state.asset_url(&format!("kit/{file}.svg"))) alt=(label);
                        }
                        strong { (label) }
                        @for ext in ["svg", "png"] {
                            " · " a download href=(state.asset_url(&format!("kit/{file}.{ext}"))) { (ext.to_uppercase()) }
                        }
                    }
                }
            }
            p { "The ZIP also includes black and white versions, a favicon and five app icon sizes." }
            h2 { "Colours" }
            p { "Ink and paper carry the page. Mint and emerald are the brand. Amber is reserved for anything that expires." }
            div class="swatches" {
                @for (name, hex, class) in [
                    ("Ink", "#0C1512", "sw-ink"), ("Paper", "#FBFBF8", "sw-paper"), ("Mint", "#5AF2C2", "sw-mint"),
                    ("Emerald", "#0A7A5E", "sw-emerald"), ("Amber", "#F3C04B", "sw-amber")
                ] {
                    div class="swatch" { i class=(class) {} span { strong { (name) } br; (hex) } }
                }
            }
            h2 { "Type" }
            p { "Schibsted Grotesk for headings and text, JetBrains Mono for code and labels. Both are open source under the SIL Open Font License." }
            h2 { "Social images" }
            div class="kit-grid" {
                @for (label, file) in [
                    ("Link preview · 1200 × 630", "og-image.png"), ("GitHub · 1280 × 640", "kit/github-cover.png"),
                    ("X · 1500 × 500", "kit/x-cover.png"), ("LinkedIn · 1584 × 396", "kit/linkedin-cover.png"),
                    ("Square post · 1080 × 1080", "kit/square.png"), ("Avatar · 1024 × 1024", "kit/avatar.png")
                ] {
                    a download href=(state.asset_url(file)) {
                        img loading="lazy" src=(state.asset_url(file)) alt="";
                        (label) " ↓"
                    }
                }
            }
        }
    }
}
