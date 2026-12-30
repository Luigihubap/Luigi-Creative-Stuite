//! The About window's data: every contributor (GitHub login always; display and real names only with recorded
//! consent) and the AI models that helped. build.rs bakes the tables into the binary from
//! contributors/contributors.json; nothing is read at run time. The framework's `AboutDialog` draws them.

use craft::ui::dialog::DialogId;
use craft::ui::patterns::form_dialogs::{AboutInfo, AboutTab, Contributor as CreditedPerson, Credits, HostedAbout, HostedReport, ModelCredit};

use crate::LabsGraphicsApp;

/// One contributor row as build.rs bakes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contributor {
    /// The GitHub login.
    pub login: &'static str,
    /// The display name, present only with recorded consent.
    pub display_name: Option<&'static str>,
    /// The real name, present only with recorded consent.
    pub real_name: Option<&'static str>,
    /// Merged pull requests.
    pub prs: u64,
    /// Commits.
    pub commits: u64,
    /// Lines added.
    pub lines_added: u64,
    /// Lines deleted.
    pub lines_deleted: u64,
    /// Binary assets added.
    pub binary_added: u64,
    /// Binary assets deleted.
    pub binary_deleted: u64,
    /// ISO 8601 UTC; empty for someone credited only through a merged PR.
    pub first_commit: &'static str,
    /// ISO 8601 UTC of the last commit; empty like `first_commit`.
    pub last_commit: &'static str,
}

/// One AI model row as build.rs bakes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// The company that made the model.
    pub company: &'static str,
    /// The model's name.
    pub model: &'static str,
    /// The model's version.
    pub version: &'static str,
    /// Commits the model took part in.
    pub commits: u64,
    /// Lines added.
    pub lines_added: u64,
    /// Lines deleted.
    pub lines_deleted: u64,
}

include!(concat!(env!("OUT_DIR"), "/credits.rs"));

/// Whether the About window lists the baked contributors and AI models. Off for now: Labs Graphics
/// shows its own credits instead (set to true, or fill contributors/contributors.json, to bring them back).
const SHOW_CREDITS: bool = false;

/// The framework's credits rows, built from the baked tables.
pub fn credits() -> Credits {
    if !SHOW_CREDITS {
        return Credits::new(Vec::new(), Vec::new(), 0);
    }
    let people: Vec<CreditedPerson> = CONTRIBUTORS
        .iter()
        .map(|c| {
            let mut person = CreditedPerson::new(c.login)
                .counts(c.prs, c.commits)
                .lines(c.lines_added, c.lines_deleted)
                .binary(c.binary_added, c.binary_deleted)
                .active(c.first_commit, c.last_commit);
            if let Some(name) = c.display_name {
                person = person.display_name(name);
            }
            if let Some(name) = c.real_name {
                person = person.real_name(name);
            }
            person
        })
        .collect();
    let models: Vec<ModelCredit> =
        MODELS.iter().map(|m| ModelCredit::new(m.company, m.model, m.version).work(m.commits, m.lines_added, m.lines_deleted)).collect();
    Credits::new(people, models, TOTAL_COMMITS)
}

/// The About tab's contents: name, blurb, version, the community button and the project links.
pub fn about_info(_app: &LabsGraphicsApp) -> AboutInfo {
    about_info_for(crate::os_window::identity(), labsgraphics_engine::build_info::long_version(), labsgraphics_engine::build_info::git_sha())
}

fn about_info_for(identity: crate::os_window::LaunchIdentity, version: String, commit: Option<&str>) -> AboutInfo {
    let nightly = identity == crate::os_window::LaunchIdentity::NightlyV1;
    // Links (website, GitHub, Discord, problem reports) are hidden for now: Labs Graphics has no pages of its own yet.
    let version = if nightly { nightly_about_version(&version, commit) } else { version };
    AboutInfo::new(crate::os_window::name_for(identity), tl!("Luigi Art Creative Studios"), version)
        .built_with("Based on the open-source PhotoCraft (MIT OR Apache-2.0) · egui · wgpu")
}

fn nightly_about_version(version: &str, commit: Option<&str>) -> String {
    format!("{version}\nCommit: {}", commit.filter(|value| !value.is_empty()).unwrap_or("unavailable"))
}

/// Opens the About dialog on `tab`.
pub fn open_about(app: &mut LabsGraphicsApp, tab: AboutTab) -> DialogId {
    let dialog = HostedAbout::new(about_info(app), credits()).tab(tab);
    app.framework.dialogs.open(dialog)
}

/// Opens Help › System Info: the version line as the summary, the platform and graphics facts as lines.
pub fn open_system_info(app: &mut LabsGraphicsApp) -> DialogId {
    let mut lines = crate::gpu_status::system_info_ui(app);
    let summary = if lines.is_empty() { String::new() } else { lines.remove(0) };
    app.framework.dialogs.open(HostedReport::new(tl!("System Info"), summary, lines))
}

/// The result pump (a `TAKERS` row): opens a link the About dialog took and copies System Info. Each call takes only
/// what the dialogs filed since the last call.
pub(crate) fn take(app: &mut LabsGraphicsApp, ctx: &egui::Context) {
    if let Some(url) = app.framework.dialogs.get_mut::<HostedAbout>().and_then(HostedAbout::take_link) {
        crate::links::open(app, ctx, &url);
    }
    // Issue reports take the English lines whatever the interface language, as the Copy button always has.
    if app.framework.dialogs.get_mut::<HostedReport>().and_then(HostedReport::take_copied).is_some() {
        ctx.copy_text(crate::gpu_status::system_info(app).join("\n"));
    }
}

#[cfg(test)]
mod nightly_about_tests {
    use super::*;
    use crate::os_window::LaunchIdentity;

    #[test]
    fn stable_about_shows_its_name_and_version_with_no_links() {
        let info = about_info_for(LaunchIdentity::Stable, "0.23.1 (dev build)".into(), None);
        let expected = AboutInfo::new("Labs Graphics", "", "0.23.1 (dev build)".to_owned());
        assert_eq!(info.app_name, expected.app_name);
        assert_eq!(info.version, expected.version);
        assert!(info.links.is_empty());
        assert!(info.community.is_none());
    }

    #[test]
    fn nightly_about_names_its_channel_with_no_links() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let version = "0.23.1-nightly.20261121.17.1.g0123456789ab";
        let info = about_info_for(LaunchIdentity::NightlyV1, version.into(), Some(commit));
        let expected = AboutInfo::new("Labs Graphics Nightly", "", nightly_about_version(version, Some(commit)));
        assert_eq!(info.app_name, expected.app_name);
        assert_eq!(info.version, expected.version);
        assert!(info.links.is_empty());
        assert!(info.community.is_none());
    }

    #[test]
    fn nightly_about_retains_the_full_tag_and_commit_without_inventing_missing_provenance() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let version = "0.23.1-nightly.20261121.17.1.g0123456789ab";
        assert_eq!(nightly_about_version(version, Some(commit)), format!("{version}\nCommit: {commit}"));
        assert_eq!(nightly_about_version(version, None), format!("{version}\nCommit: unavailable"));
        assert_eq!(nightly_about_version(version, Some("")), format!("{version}\nCommit: unavailable"));
    }
}
