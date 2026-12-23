use crate::admin::Account;
use crate::waitlist::Entry;
use maud::{Markup, html};
use uuid::Uuid;

/// Who asked for access, newest first, each with a button that emails an invitation.
fn waitlist(entries: &[Entry]) -> Markup {
    html! {
        h2 id="waitlist" { "Waitlist" }
        p class="muted admin-description" { "Inviting emails a private sign-up link. Inviting again replaces the earlier link." }
        @if entries.is_empty() {
            div class="empty" { p { "Nobody is waiting." } }
        } @else {
            div class="admin-table-wrap" role="region" aria-label="Waitlist" tabindex="0" {
                table class="admin-table" {
                    caption { "Access requests" }
                    thead { tr {
                        th scope="col" { "Email" }
                        th scope="col" { "Use" }
                        th scope="col" { "Asked" }
                        th scope="col" { "Status" }
                        th scope="col" { span class="visually-hidden" { "Action" } }
                    } }
                    tbody {
                        @for entry in entries {
                            tr {
                                th scope="row" { a href={ "mailto:" (entry.email) } { (entry.email) } }
                                td class="admin-note" { (entry.use_case) }
                                td { (entry.created_at.date()) }
                                td {
                                    @if entry.joined { "Joined" }
                                    @else if let Some(invited) = entry.invited_at { "Invited " (invited.date()) }
                                    @else { "Waiting" }
                                }
                                td {
                                    @if !entry.joined {
                                        form method="post" action={ "/admin/waitlist/" (entry.id) "/invite" } {
                                            button class="btn" type="submit" { (if entry.invited_at.is_some() { "Invite again" } else { "Invite" }) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn page(
    accounts: &[Account],
    next: Option<Uuid>,
    paginated: bool,
    entries: &[Entry],
    notice: Option<&str>,
) -> Markup {
    html! {
        section class="page admin-page" {
            div class="page-head" {
                div {
                    h1 { "Admin" }
                    p class="lede" { "An overview of " (super::SITE_NAME) " accounts." }
                }
                a class="btn" href="/dashboard" { "Back to dashboard" }
            }
            @if let Some(notice) = notice { p class="alert" role="status" { (notice) } }
            (waitlist(entries))
            h2 { "Users" }
            p class="muted admin-description" { "Showing up to 50 accounts per page, newest first." }
            @if accounts.is_empty() {
                div class="empty" { p { "No users on this page." } }
            } @else {
                div class="admin-table-wrap" role="region" aria-label="User accounts" tabindex="0" {
                    table class="admin-table" {
                        caption { "User accounts and access" }
                        thead { tr {
                            th scope="col" { "Email" }
                            th scope="col" { "Joined" }
                            th scope="col" { "Role" }
                        } }
                        tbody {
                            @for account in accounts {
                                tr {
                                    th scope="row" { (account.email) }
                                    td { (account.created_at.date()) }
                                    td { (if account.is_admin { "Admin" } else { "User" }) }
                                }
                            }
                        }
                    }
                }
            }
            nav class="admin-pagination" aria-label="User pagination" {
                @if paginated { a class="btn" href="/admin" { "Newest users" } }
                @if let Some(before) = next { a class="btn" href={ "/admin?before=" (before) } { "Older users" } }
            }
        }
    }
}
