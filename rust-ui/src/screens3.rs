//! UI-3 view-models: Settings, Backup, Migrate, Stats, Onboarding, Login.
//! Pure Rust state the Slint shell renders; seam to rust-core batch APIs
//! (settings rules, backup summarize, migration plan) and app services.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingRow { pub key: String, pub title: String, pub section: String, pub enabled: bool, pub summary: String }

#[derive(Debug, Default)]
pub struct SettingsModel { pub rows: Vec<SettingRow>, pub query: String }
impl SettingsModel {
    pub fn visible(&self) -> Vec<&SettingRow> {
        let q = self.query.trim().to_lowercase();
        self.rows.iter().filter(|r| q.is_empty() || r.title.to_lowercase().contains(&q) || r.section.to_lowercase().contains(&q)).collect()
    }
    pub fn sections(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in self.visible() { if !out.contains(&r.section) { out.push(r.section.clone()); } }
        out
    }
    pub fn toggle(&mut self, key: &str) -> Option<bool> {
        let row = self.rows.iter_mut().find(|r| r.key == key)?;
        row.enabled = !row.enabled; Some(row.enabled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupPhase { Idle, Creating, Restoring, Done, Failed }
#[derive(Debug, Clone)]
pub struct BackupModel { pub phase: BackupPhase, pub include_library: bool, pub include_categories: bool, pub include_history: bool, pub include_settings: bool, pub progress_pct: u8, pub message: String }
impl Default for BackupModel {
    fn default() -> Self { Self { phase: BackupPhase::Idle, include_library: true, include_categories: true, include_history: true, include_settings: false, progress_pct: 0, message: String::new() } }
}
impl BackupModel {
    pub fn can_start(&self) -> bool { matches!(self.phase, BackupPhase::Idle | BackupPhase::Done | BackupPhase::Failed) && (self.include_library || self.include_categories || self.include_history || self.include_settings) }
    pub fn start(&mut self, restore: bool) -> bool {
        if !self.can_start() { return false; }
        self.phase = if restore { BackupPhase::Restoring } else { BackupPhase::Creating };
        self.progress_pct = 0; true
    }
    pub fn set_progress(&mut self, pct: u8) { self.progress_pct = pct.min(100); if self.progress_pct == 100 { self.phase = BackupPhase::Done; } }
    pub fn fail(&mut self, msg: impl Into<String>) { self.phase = BackupPhase::Failed; self.message = msg.into(); }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrateCandidate { pub title: String, pub source: String, pub chapters: i32, pub selected: bool }
#[derive(Debug, Default)]
pub struct MigrateModel { pub from_source: String, pub candidates: Vec<MigrateCandidate> }
impl MigrateModel {
    pub fn toggle(&mut self, idx: usize) -> bool { match self.candidates.get_mut(idx) { Some(c) => { c.selected = !c.selected; true } None => false } }
    pub fn select_all(&mut self, value: bool) { for c in &mut self.candidates { c.selected = value; } }
    pub fn selected_count(&self) -> usize { self.candidates.iter().filter(|c| c.selected).count() }
    pub fn can_migrate(&self) -> bool { self.selected_count() > 0 }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatsModel { pub library_count: i64, pub chapters_read: i64, pub chapters_downloaded: i64, pub reading_minutes: i64, pub sources_used: i64 }
impl StatsModel {
    pub fn avg_minutes_per_chapter(&self) -> f64 { if self.chapters_read <= 0 { 0.0 } else { self.reading_minutes.max(0) as f64 / self.chapters_read as f64 } }
    pub fn download_ratio_pct(&self) -> u8 { if self.chapters_read <= 0 { 0 } else { ((self.chapters_downloaded.max(0) * 100) / self.chapters_read).min(100) as u8 } }
    pub fn rows(&self) -> Vec<(String, String)> {
        vec![("Library".into(), self.library_count.to_string()), ("Chapters read".into(), self.chapters_read.to_string()),
             ("Downloaded".into(), self.chapters_downloaded.to_string()), ("Reading time".into(), format!("{} min", self.reading_minutes)),
             ("Sources".into(), self.sources_used.to_string())]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingStep { Welcome, Storage, Theme, Extensions, Done }
#[derive(Debug, Clone)]
pub struct OnboardingModel { pub step: OnboardingStep, pub storage_chosen: bool, pub theme_dark: bool }
impl Default for OnboardingModel { fn default() -> Self { Self { step: OnboardingStep::Welcome, storage_chosen: false, theme_dark: true } } }
impl OnboardingModel {
    pub fn can_continue(&self) -> bool { self.step != OnboardingStep::Storage || self.storage_chosen }
    pub fn advance(&mut self) -> bool {
        if !self.can_continue() { return false; }
        self.step = match self.step { OnboardingStep::Welcome => OnboardingStep::Storage, OnboardingStep::Storage => OnboardingStep::Theme, OnboardingStep::Theme => OnboardingStep::Extensions, OnboardingStep::Extensions | OnboardingStep::Done => OnboardingStep::Done };
        true
    }
    pub fn back(&mut self) {
        self.step = match self.step { OnboardingStep::Welcome | OnboardingStep::Storage => OnboardingStep::Welcome, OnboardingStep::Theme => OnboardingStep::Storage, OnboardingStep::Extensions => OnboardingStep::Theme, OnboardingStep::Done => OnboardingStep::Extensions };
    }
    pub fn progress_pct(&self) -> u8 { match self.step { OnboardingStep::Welcome => 0, OnboardingStep::Storage => 25, OnboardingStep::Theme => 50, OnboardingStep::Extensions => 75, OnboardingStep::Done => 100 } }
}

/// Login form state only; credentials are never stored in the model beyond
/// the transient field the shell owns, and validation is pure.
#[derive(Debug, Clone, Default)]
pub struct LoginModel { pub service: String, pub username: String, pub password_len: usize, pub busy: bool, pub error: String }
impl LoginModel {
    pub fn can_submit(&self) -> bool { !self.busy && !self.username.trim().is_empty() && self.password_len > 0 }
    pub fn validation_error(&self) -> Option<&'static str> {
        if self.username.trim().is_empty() { Some("Username required") } else if self.password_len == 0 { Some("Password required") } else { None }
    }
}

pub fn demo_settings() -> SettingsModel {
    let mk = |key: &str, title: &str, section: &str, enabled: bool| SettingRow { key: key.into(), title: title.into(), section: section.into(), enabled, summary: String::new() };
    SettingsModel { query: String::new(), rows: vec![
        mk("theme_dark", "Dark theme", "Appearance", true), mk("reader_mode", "Reading mode", "Reader", true),
        mk("downloads_wifi", "Download on Wi-Fi only", "Downloads", true), mk("analytics", "Analytics", "Privacy", false),
        mk("translate", "Translate overlay", "Translate", true), mk("tracking", "Trackers", "Tracking", false),
    ] }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn settings_search_sections_toggle() {
        let mut m = demo_settings(); assert_eq!(m.visible().len(), 6);
        m.query = "reader".into(); assert_eq!(m.visible().len(), 1);
        m.query = String::new(); assert!(m.sections().contains(&"Privacy".to_string()));
        assert_eq!(m.toggle("analytics"), Some(true)); assert_eq!(m.toggle("nope"), None);
    }
    #[test] fn backup_lifecycle() {
        let mut b = BackupModel::default(); assert!(b.can_start()); assert!(b.start(false)); assert!(!b.start(true));
        b.set_progress(150); assert_eq!(b.progress_pct, 100); assert_eq!(b.phase, BackupPhase::Done);
        b.include_library = false; b.include_categories = false; b.include_history = false; assert!(!b.can_start());
    }
    #[test] fn migrate_selection() {
        let mut m = MigrateModel { from_source: "Old".into(), candidates: vec![
            MigrateCandidate { title: "A".into(), source: "New".into(), chapters: 10, selected: false },
            MigrateCandidate { title: "B".into(), source: "New".into(), chapters: 5, selected: true }] };
        assert!(m.can_migrate()); assert!(m.toggle(0)); assert_eq!(m.selected_count(), 2);
        m.select_all(false); assert!(!m.can_migrate()); assert!(!m.toggle(99));
    }
    #[test] fn stats_math_clamps() {
        let s = StatsModel { library_count: 3, chapters_read: 4, chapters_downloaded: 99, reading_minutes: 60, sources_used: 2 };
        assert_eq!(s.avg_minutes_per_chapter(), 15.0); assert_eq!(s.download_ratio_pct(), 100); assert_eq!(s.rows().len(), 5);
        assert_eq!(StatsModel::default().avg_minutes_per_chapter(), 0.0);
    }
    #[test] fn onboarding_gates_storage() {
        let mut o = OnboardingModel::default(); assert!(o.advance());
        assert!(!o.advance()); o.storage_chosen = true; assert!(o.advance()); assert_eq!(o.progress_pct(), 50);
        o.back(); assert_eq!(o.step, OnboardingStep::Storage);
    }
    #[test] fn login_validation() {
        let mut l = LoginModel::default(); assert_eq!(l.validation_error(), Some("Username required")); assert!(!l.can_submit());
        l.username = " nimda ".into(); assert_eq!(l.validation_error(), Some("Password required"));
        l.password_len = 8; assert!(l.can_submit()); l.busy = true; assert!(!l.can_submit());
    }
}
