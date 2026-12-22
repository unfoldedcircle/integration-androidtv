//! The keeper of ADB's lists without the device task: a TV with the simulated ADB device and the
//! connection the keeper is given.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adb_client::{Client, Key, Options};
use fake_tv::adb::helper::{HelperConfig, HelperFault};
use fake_tv::adb::{AdbConfig, AdbRecord, SimulatedAdb};
use intg_androidtv::adb::front::Now;
use intg_androidtv::adb::keeper::Keeper;
use intg_androidtv::apps::Apps;
use intg_androidtv::store::TvStore;
use ucr_integration::artwork::ArtworkStore;

use super::adb::{A, ALL_ANSWERS, TV, adb_tv, has_inputs, kept, key, text};
use super::{TestDir, eventually};

pub const SECOND: Duration = Duration::from_secs(1);
pub const MINUTE: Duration = Duration::from_secs(60);

/// Lets the keeper do what it would do now, before a test looks that nothing happened.
pub async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

/// The keeper of one TV with ADB, the simulated device, and the connection between them.
pub struct Tv {
    pub adb: SimulatedAdb,
    pub keeper: Keeper,
    /// Every list the keeper published after its first one, as [`text`].
    published: Arc<Mutex<Vec<String>>>,
    pub client: Option<Client>,
    pub data: TestDir,
    pub store: TvStore,
    /// Where the keeper keeps the images of the apps; `None` for a keeper that keeps none.
    pub artwork: Option<ArtworkStore>,
    _dir: TestDir,
}

impl Tv {
    /// A keeper with the data directory `data`, not connected yet.
    pub async fn start(config: AdbConfig, data: TestDir, shield: bool) -> Self {
        Self::start_keeping(config, data, shield, None).await
    }

    /// The same, with the artwork store `artwork` for the images of the apps.
    pub async fn start_keeping(
        config: AdbConfig,
        data: TestDir,
        shield: bool,
        artwork: Option<ArtworkStore>,
    ) -> Self {
        let dir = TestDir::new();
        let (store, _) = TvStore::open(dir.path()).await.expect("a store");
        let stored = store.devices().replace(vec![adb_tv(TV, A)]).await;
        stored.expect("stored");
        let (keeper, published) = keeper(&data, &store, shield, artwork.clone());
        Self {
            adb: SimulatedAdb::start(config).await,
            keeper,
            published,
            client: None,
            data,
            store,
            artwork,
            _dir: dir,
        }
    }

    /// A connected TV set with the helper `config`, whose lists were read.
    pub async fn read(config: HelperConfig) -> Self {
        Self::read_from(config, "Kodi,Plex").await
    }

    /// The same with a helper that tells the apps `apps`.
    pub async fn read_from(config: HelperConfig, apps: &str) -> Self {
        let mut tv = Self::start(AdbConfig::default(), TestDir::new(), false).await;
        has_inputs(&tv.adb);
        tv.adb.set_helper(config);
        tv.connect().await;
        tv.wait(&format!("{ALL_ANSWERS}|{apps}")).await;
        tv
    }

    pub async fn connect(&mut self) {
        let options = Options::new(Key::from_pem(&key().pem).expect("a key"));
        let client = Client::connect(self.adb.address(), self.adb.port(), options).await;
        let client = client.expect("connected");
        self.keeper.connected(client.requests());
        self.client = Some(client);
    }

    /// The connection ends, and the keeper is told.
    pub fn disconnect(&mut self) {
        self.client = None;
        self.keeper.disconnected();
    }

    /// The TV ends the connection, and the keeper is told.
    pub async fn lose(&mut self) {
        self.adb.close_connections();
        self.wait_for("closed", |record| record.open == 0).await;
        self.keeper.connection_lost();
        self.client = None;
    }

    /// The driver starts again: another keeper on the same data directory.
    pub async fn restart(self) -> Self {
        let Self { keeper: old, .. } = self;
        old.stop().await;
        let (keeper, published) = keeper(&self.data, &self.store, false, self.artwork.clone());
        Self {
            keeper,
            published,
            client: None,
            ..self
        }
    }

    pub fn lists(&self) -> String {
        text(&self.keeper.lists().borrow())
    }

    pub async fn wait(&self, lists: &str) {
        eventually(lists, || self.lists() == lists).await;
    }

    /// What the keeper tells of the TV now.
    pub fn now(&self) -> Arc<Now> {
        self.keeper.now().borrow().clone()
    }

    /// Waits until what the keeper tells of the TV now satisfies `condition`; `what` names it.
    pub async fn wait_now(&self, what: &str, condition: impl Fn(&Now) -> bool) -> Arc<Now> {
        eventually(what, || condition(&self.now())).await;
        self.now()
    }

    pub fn published(&self) -> Vec<String> {
        self.published.lock().expect("a list").clone()
    }

    pub fn kept(&self) -> Option<String> {
        fs::read_to_string(kept(&self.data, TV)).ok()
    }

    /// Waits until the file holds `part`.
    pub async fn wait_kept(&self, part: &str) {
        eventually(part, || self.kept().is_some_and(|kept| kept.contains(part))).await;
    }

    /// How often the helper was started.
    pub fn runs(&self) -> usize {
        self.adb.record().helper_runs().count()
    }

    pub async fn wait_runs(&self, runs: usize) {
        eventually(&format!("{runs} starts"), || self.runs() == runs).await;
    }

    /// The helper is started now for the `runs`th time: not a second later, since time goes on while
    /// a test waits.
    pub async fn runs_now(&self, runs: usize) {
        let now = tokio::time::timeout(SECOND * 7 / 10, self.wait_runs(runs)).await;
        assert!(now.is_ok(), "{} starts instead of {runs}", self.runs());
    }

    pub async fn wait_for(&self, what: &str, condition: impl Fn(&AdbRecord) -> bool) {
        eventually(what, || condition(&self.adb.record())).await;
    }

    /// The helper that runs exits with `exit_code`; the next one runs as it should.
    pub async fn end_helper(&self, exit_code: u8) {
        self.adb.set_helper_fault(Some(exiting(exit_code)));
        self.wait_for("the end", |record| record.helpers_running() == 0)
            .await;
        self.adb.set_helper_fault(None);
        settle().await;
    }

    /// The connection still works, and the keeper did nothing the protocols do not allow.
    pub fn assert_no_violation(&self) {
        let violations = self.adb.record().violations;
        assert_eq!(violations, Vec::<String>::new());
    }
}

/// A keeper on the data directory, and what it publishes.
fn keeper(
    data: &TestDir,
    store: &TvStore,
    shield: bool,
    artwork: Option<ArtworkStore>,
) -> (Keeper, Arc<Mutex<Vec<String>>>) {
    let dir = intg_androidtv::adb::dir_of(data.path(), TV);
    let apps = Arc::new(Apps::built_in());
    let keeper = Keeper::start(TV.to_owned(), dir, store.clone(), shield, apps, artwork);
    let mut lists = keeper.lists();
    let published = Arc::new(Mutex::new(Vec::new()));
    let seen = published.clone();
    tokio::spawn(async move {
        while lists.changed().await.is_ok() {
            let lists = text(&lists.borrow_and_update());
            seen.lock().expect("a list").push(lists);
        }
    });
    (keeper, published)
}

/// The fault of a helper that ends with `exit_code` at once, also when it was started again.
pub fn exiting(exit_code: u8) -> HelperFault {
    HelperFault::ExitAfterLines {
        lines: 0,
        exit_code,
        error_text: String::new(),
    }
}

/// The fault of a helper that ends before it greets.
pub fn not_greeting(exit_code: u8) -> HelperFault {
    HelperFault::ExitBeforeGreeting {
        exit_code,
        error_text: "uc-adb-helper: an invented reason\n".to_owned(),
    }
}

/// A kept file with one input of the shell and one app.
pub const LIST: &str = r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[{"package":"com.example.kodi","name":"Kodi"}],"inputs":[{"id":"com.example/.S/HW2","name":"Kept","port":1}],"inputs_from":["shell"]}"#;
