//! Air conditioner module: the air conditioner, through SmartThings. One thread talks to the service, because each
//! renewal of a key ends the one before. It sleeps until it is asked something.
//!
//! The module keeps to its own files. The program has a few lines marked `Air conditioner module` that hand over to
//! these, so that new versions of the program come in without touching what is here.
use crate::jobs::{Link, Msg};
use crate::state::{Act, Field, State};
use smooth_core::ac::{self, Ac, Access, Change, Draft, Unit};
use smooth_platform::{ac_net, util};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const API: &str = "https://api.smartthings.com/v1/devices";
const OAUTH: &str = "https://api.smartthings.com/oauth";
/// Where the browser returns to after signing in. The app at SmartThings has to be registered with it.
pub const RETURN: &str = "http://localhost:61980/smooth";
const PORT: u16 = 61980;
/// The service needs a moment until it tells what it was just told.
const SETTLE: Duration = Duration::from_millis(2500);
const PATIENCE: Duration = Duration::from_secs(300);

/// Symbols of Segoe Fluent Icons the program has no name for.
pub const THERMOMETER: char = '\u{E9CA}';
pub const MINUS: char = '\u{E738}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The key is over, or was never one.
    Key,
    /// The key is good, but may not do this, or the plan of the account does not allow it.
    Refused,
    /// Too many questions this month.
    Limit,
    /// No network, or the service or the device does not answer.
    Away,
    /// There is no air conditioner on this account.
    None,
    SignIn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tie {
    /// Never connected.
    #[default]
    Off,
    /// Asked, and no answer yet.
    Waiting,
    /// The browser is open.
    SigningIn,
    Good,
    Bad(Trouble),
}

pub struct Answer {
    /// The change this already knows about. Older answers would undo what was just clicked.
    pub turn: u64,
    pub what: Result<(Ac, Vec<Unit>), Trouble>,
}

pub enum Ask {
    /// Which of several; empty takes the first.
    Unit(String),
    Read(u64),
    Do(u64, Vec<Change>),
    Key(String),
    SignIn {
        client: String,
        secret: String,
    },
    Signed(u64, Option<Access>),
    Forget,
}

/// What the program keeps of the air conditioner: one field of its state.
#[derive(Clone, Default)]
pub struct View {
    pub ac: Option<Ac>,
    pub tie: Tie,
    pub units: Vec<Unit>,
    /// A schedule being written.
    pub draft: Option<Draft>,
}

/// Changes that wait to be sent, and how many there have been: one field of the program.
#[derive(Default)]
pub struct Pending {
    pub changes: Vec<Change>,
    pub turn: u64,
}

/// What a click asks of the module.
#[derive(Clone)]
pub enum AcAct {
    Do(Change),
    Forget,
    Plan(PlanAct),
}

/// Writing a schedule.
#[derive(Clone)]
pub enum PlanAct {
    New,
    Edit(String),
    Draft(Rc<dyn Fn(&mut Draft)>),
    Save,
    Cancel,
}

/// The fields the module writes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AcField {
    /// A key for SmartThings.
    Key,
    Client,
    Secret,
    /// When a schedule switches it on, and off.
    OnAt,
    OffAt,
}

/// The times the module wakes up at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcTick {
    /// Look at the air conditioner.
    Look,
    /// Tell it what was clicked.
    Send,
}

/// Tell the air conditioner.
pub fn act(c: Change) -> Act {
    Act::Ac(AcAct::Do(c))
}
pub fn plan(p: PlanAct) -> Act {
    Act::Ac(AcAct::Plan(p))
}
/// Shown as dots, never copied out, and forgotten when the panel closes.
pub fn secret(f: Field) -> bool {
    matches!(f, Field::Ac(AcField::Key | AcField::Secret))
}
/// Seconds to add to UTC for the user's clock, to the quarter hour.
pub fn offset(st: &State) -> i64 {
    let o = st.now - util::now();
    (o as f64 / 900.0).round() as i64 * 900
}

fn file() -> PathBuf {
    util::data_dir().join("smartthings.bin")
}
/// Whether there is something to ask with.
pub fn connected() -> bool {
    file().exists()
}
fn load() -> Access {
    let text = std::fs::read(file()).ok().and_then(|b| ac_net::unseal(&b));
    text.and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}
fn save(a: &Access) -> bool {
    let sealed = serde_json::to_vec(a).ok().and_then(|t| ac_net::seal(&t));
    sealed.is_some_and(|b| smooth_core::store::write_atomic(&file(), &b).is_ok())
}

pub fn start(link: &Link) -> Sender<Ask> {
    let (tx, rx) = channel();
    let (link, me) = (link.clone(), tx.clone());
    util::thread("air conditioner", move || Worker { link, me, access: load(), units: vec![], unit: String::new() }.run(rx));
    tx
}

/// Only the latest attempt to sign in counts.
static ATTEMPT: AtomicU64 = AtomicU64::new(0);

struct Worker {
    link: Link,
    me: Sender<Ask>,
    access: Access,
    units: Vec<Unit>,
    unit: String,
}
impl Worker {
    fn run(mut self, rx: Receiver<Ask>) {
        // A look at what became of a change.
        let mut again: Option<(u64, Instant)> = None;
        loop {
            let ask = match again {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some((_, at)) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match ask {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some((turn, _)) = again.take() {
                        self.tell(turn);
                    }
                }
                Ok(Ask::Unit(u)) => (self.unit, again) = (u, None),
                // One is on its way already.
                Ok(Ask::Read(_)) if again.is_some() => {}
                Ok(Ask::Read(turn)) => self.tell(turn),
                Ok(Ask::Do(turn, all)) => match self.send(&all) {
                    Ok(()) => {
                        if all.iter().any(Change::plan) {
                            // The unit takes a moment to have it.
                            std::thread::sleep(Duration::from_millis(1500));
                            let _ = self.refresh();
                        }
                        again = Some((turn, Instant::now() + SETTLE));
                    }
                    Err(e) => self.say(turn, Err(e)),
                },
                Ok(Ask::Key(key)) => {
                    ATTEMPT.fetch_add(1, SeqCst);
                    self.take(Access { key, ..Default::default() });
                }
                Ok(Ask::SignIn { client, secret }) => sign_in(&self.me, client, secret),
                Ok(Ask::Signed(n, a)) if n == ATTEMPT.load(SeqCst) => match a {
                    Some(a) => self.take(a),
                    None => self.say(u64::MAX, Err(Trouble::SignIn)),
                },
                Ok(Ask::Signed(..)) => {}
                Ok(Ask::Forget) => {
                    ATTEMPT.fetch_add(1, SeqCst);
                    again = None;
                    (self.access, self.units) = (Access::default(), vec![]);
                    let _ = std::fs::remove_file(file());
                }
            }
        }
    }
    fn say(&self, turn: u64, what: Result<(Ac, Vec<Unit>), Trouble>) {
        self.link.send(Msg::Ac(Answer { turn, what }));
    }
    fn tell(&mut self, turn: u64) {
        let what = self.look();
        self.say(turn, what);
    }
    /// Try new access, and keep it only if it is good for something.
    fn take(&mut self, a: Access) {
        let before = std::mem::replace(&mut self.access, a);
        self.units.clear();
        let what = self.look();
        if matches!(what, Err(Trouble::Key | Trouble::Refused)) && !self.access.renews() {
            self.access = before;
        } else {
            save(&self.access);
        }
        self.say(u64::MAX, what);
    }
    fn look(&mut self) -> Result<(Ac, Vec<Unit>), Trouble> {
        let u = self.which()?;
        let text = self.ask("GET", &format!("{API}/{}/status", u.id), None)?;
        let ac = ac::status(&text, &u.name).ok_or(Trouble::Away)?;
        Ok((ac, self.units.clone()))
    }
    fn send(&mut self, all: &[Change]) -> Result<(), Trouble> {
        let u = self.which()?;
        self.ask("POST", &format!("{API}/{}/commands", u.id), Some(&ac::commands(all))).map(drop)
    }
    fn refresh(&mut self) -> Result<(), Trouble> {
        let u = self.which()?;
        self.ask("POST", &format!("{API}/{}/commands", u.id), Some(&ac::refresh())).map(drop)
    }
    fn which(&mut self) -> Result<Unit, Trouble> {
        if self.units.is_empty() {
            self.units = ac::units(&self.ask("GET", API, None)?);
        }
        let own = self.units.iter().find(|u| u.id == self.unit);
        own.or(self.units.first()).cloned().ok_or(Trouble::None)
    }
    fn ask(&mut self, verb: &str, url: &str, body: Option<&str>) -> Result<String, Trouble> {
        if self.access.key.is_empty() {
            return Err(Trouble::Key);
        }
        if self.access.stale(util::now()) {
            self.renew()?;
        }
        let mut answer = self.once(verb, url, body)?;
        if answer.0 == 401 && self.access.renews() {
            self.renew()?;
            answer = self.once(verb, url, body)?;
        }
        match answer.0 {
            200..=299 => Ok(answer.1),
            401 => Err(Trouble::Key),
            402 | 403 => Err(Trouble::Refused),
            429 => Err(Trouble::Limit),
            code => {
                if code == 404 {
                    // It may have been removed from the account.
                    self.units.clear();
                }
                Err(Trouble::Away)
            }
        }
    }
    fn once(&self, verb: &str, url: &str, body: Option<&str>) -> Result<(u32, String), Trouble> {
        let headers = format!("Authorization: Bearer {}\r\nAccept: application/json\r\nContent-Type: application/json", self.access.key);
        ac_net::ask(verb, url, &headers, body.unwrap_or("")).map_err(|_| Trouble::Away)
    }
    fn renew(&mut self) -> Result<(), Trouble> {
        let form = format!("grant_type=refresh_token&client_id={}&refresh_token={}", encode(&self.access.client), encode(&self.access.refresh));
        let (code, text) = token(&self.access, &form).ok_or(Trouble::Away)?;
        match code {
            200 if self.access.renew(&text, util::now()) => {
                save(&self.access);
                Ok(())
            }
            400 | 401 => Err(Trouble::Key),
            _ => Err(Trouble::Away),
        }
    }
}

fn encode(s: &str) -> String {
    smooth_core::search::encode(s)
}
fn token(a: &Access, form: &str) -> Option<(u32, String)> {
    let who = ac_net::base64(format!("{}:{}", a.client, a.secret).as_bytes())?;
    let headers = format!("Authorization: Basic {who}\r\nAccept: application/json\r\nContent-Type: application/x-www-form-urlencoded");
    ac_net::ask("POST", &format!("{OAUTH}/token"), &headers, form).ok()
}

/// Opens the browser and waits for it to come back.
fn sign_in(to: &Sender<Ask>, client: String, secret: String) {
    let turn = ATTEMPT.fetch_add(1, SeqCst) + 1;
    let to = to.clone();
    util::thread("sign in", move || {
        let access = signed(turn, client, secret);
        let _ = to.send(Ask::Signed(turn, access));
    });
}
fn signed(turn: u64, client: String, secret: String) -> Option<Access> {
    let since = Instant::now();
    let current = || ATTEMPT.load(SeqCst) == turn && since.elapsed() < PATIENCE;
    let listener = loop {
        // An attempt before this one may still be letting go of it.
        match TcpListener::bind(("127.0.0.1", PORT)) {
            Ok(l) => break l,
            Err(_) if since.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return None,
        }
    };
    listener.set_nonblocking(true).ok()?;
    let state = ac_net::random_hex()?;
    let scope = encode("r:devices:* x:devices:*");
    util::open(&format!("{OAUTH}/authorize?response_type=code&client_id={}&scope={scope}&redirect_uri={}&state={state}", encode(&client), encode(RETURN)));
    let mut access = Access { client, secret, ..Default::default() };
    while current() {
        let Ok((mut s, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let _ = (s.set_nonblocking(false), s.set_read_timeout(Some(Duration::from_secs(2))));
        let mut b = [0u8; 4096];
        let n = s.read(&mut b).unwrap_or(0);
        let Some(code) = ac::code(&String::from_utf8_lossy(&b[..n]), "/smooth", &state) else {
            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        };
        let good = code.is_ok_and(|code| {
            let form = format!("grant_type=authorization_code&client_id={}&code={code}&redirect_uri={}", encode(&access.client), encode(RETURN));
            token(&access, &form).is_some_and(|(c, text)| c == 200 && access.renew(&text, util::now()))
        });
        let page = format!("<!doctype html><meta charset=utf-8><title>Smooth</title><body style='font:18px system-ui;margin:4em'>Smooth {}", if good { "✓" } else { "✗" });
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        return good.then_some(access);
    }
    None
}

/// For the pictures `--render` makes: an air conditioner that is not there, in the scenes that start with `ac-`.
pub mod scenes {
    use super::{AcField, Tie, Trouble};
    use crate::state::{Field, Page, State, What};
    use smooth_core::ac::{Ac, Draft, Plan, Start, Step, Switch};
    use smooth_core::config::{Island, Zone};
    use smooth_core::edit::TextBox;

    pub fn pick(st: &mut State, name: &str) -> Option<Vec<What>> {
        demo(st);
        let v = &mut st.climate;
        let what = match name {
            "ac-bar" => return Some(vec![]),
            "ac" => What::Widget(Island::Ac),
            "ac-off" => {
                if let Some(a) = &mut v.ac {
                    a.on = false;
                }
                What::Widget(Island::Ac)
            }
            "ac-expired" => {
                v.tie = Tie::Bad(Trouble::Key);
                What::Widget(Island::Ac)
            }
            "ac-new" => {
                (v.ac, v.tie) = (None, Tie::Off);
                What::Widget(Island::Ac)
            }
            "ac-plan" => {
                let d = v.ac.as_ref().map(Draft::new);
                if let Some(d) = &d {
                    st.drafts.insert(Field::Ac(AcField::OnAt), TextBox::new(&format!("{:02}:{:02}", d.on_at / 60, d.on_at % 60)));
                }
                st.climate.draft = d.map(|d| Draft { days: [true, true, true, true, true, false, false], ..d });
                What::Settings(Page::Climate)
            }
            "ac-plans" => What::Settings(Page::Climate),
            "ac-setup" => {
                (v.ac, v.tie) = (None, Tie::Off);
                What::Settings(Page::Climate)
            }
            _ => return None,
        };
        Some(vec![what])
    }

    fn demo(st: &mut State) {
        st.cfg.bar.put(Island::Ac, Some(Zone::Middle));
        let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        // Times on the pictures' clock, whatever the clock of the machine drawing them says.
        let now = st.now;
        let at = |minutes: i64| smooth_platform::util::now() - now + smooth_core::date::Date::of(now).at(minutes);
        let weekdays = [true, true, true, true, true, false, false];
        let start = Start { mode: "cool".into(), target: Some(22.0), fan: "auto".into() };
        st.climate.tie = Tie::Good;
        st.climate.ac = Some(Ac {
            name: "Bedroom".into(),
            on: true,
            mode: "cool".into(),
            modes: words("auto cool dry wind heat"),
            target: Some(23.0),
            min: 16.0,
            max: 30.0,
            step: 1.0,
            room: Some(26.5),
            fan: "low".into(),
            fans: words("auto low medium high turbo"),
            extra: "off".into(),
            extras: words("off windFree speed quiet"),
            swing: "vertical".into(),
            swings: words("fixed vertical horizontal all"),
            switches: vec![(Switch::Sleep, false), (Switch::Clean, false), (Switch::Sensor, false), (Switch::Light, true), (Switch::Beep, false)],
            humidity: Some(58.0),
            plans: vec![
                Plan { id: "0".into(), enabled: true, steps: vec![Step { at: at(17 * 60 + 30), days: weekdays, start: Some(start) }, Step { at: at(23 * 60), days: weekdays, start: None }] },
                Plan { id: "1".into(), enabled: false, steps: vec![Step { at: at(6 * 60), days: [false; 7], start: None }] },
            ],
            plan_room: 10,
            fahrenheit: false,
        });
    }
}
