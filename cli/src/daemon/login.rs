//! Logins that ask the user something. A question goes to the client whose action started the
//! login and to nobody else, and a login that ends without an answer is killed before its helper
//! hears of it.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use super::helper::{Asked, Helper};
use super::hosts::{Link, failed};
use super::{Asker, Daemon, log};
use crate::proto::prompt::Question;
use crate::proto::reply::Error;
use crate::proto::state::{Connection, TunnelStatus};
use crate::proto::{Answer, ClientId, ClientKind, ForeignText, HostId, Prompt, PromptId, Secret};
use crate::ssh::question;
use crate::ssh::way::Way;

/// From the first question of an ssh to the answer of the last one. sshd ends a login after 2
/// minutes by default, and ssh would only notice after the answer.
const LOGIN_LIMIT: Duration = Duration::from_secs(115);

pub struct Login {
    pub token: String,
    /// Whose action started it. Only this client is asked.
    pub who: Asker,
    pub kind: ClientKind,
    /// What the host shows again when the login is cancelled.
    pub before: Connection,
    pub way: Way,
    /// The first one is open at the client. More than one only when several ssh ask at once.
    questions: VecDeque<Open>,
    /// ssh waits for a touch. It ends the helper itself.
    touch: Option<Touch>,
    /// What each ssh has got an answer to. The same question again means a wrong answer, but
    /// not when another ssh asks it.
    answered: Vec<(u32, String)>,
    /// When each ssh asked for the first time.
    asked: BTreeMap<u32, Instant>,
    /// The next login will most likely ask again. Not after a question about a new host key.
    pub needs_somebody: bool,
}

struct Touch {
    /// Of the helper.
    number: u64,
    until: Instant,
    _helper: Helper,
}

struct Open {
    /// Of the helper.
    number: u64,
    id: PromptId,
    /// The ssh that asks.
    process: u32,
    text: String,
    prompt: Prompt,
    helper: Helper,
    until: Instant,
}

impl Login {
    pub fn new(token: String, who: Asker, kind: ClientKind, before: Connection) -> Self {
        Self {
            token,
            who,
            kind,
            before,
            way: Way::default(),
            questions: VecDeque::new(),
            touch: None,
            answered: vec![],
            asked: BTreeMap::new(),
            needs_somebody: false,
        }
    }

    fn is_late(&self) -> bool {
        let questions = self.questions.iter().map(|open| open.until);
        let mut limits = questions.chain(self.touch.iter().map(|touch| touch.until));
        limits.any(|until| until <= Instant::now())
    }

    /// Whether the user has been asked something.
    fn has_asked(&self) -> bool {
        !self.answered.is_empty() || !self.questions.is_empty()
    }

    /// The login has worked. What ssh asks now is not about that, and it can do without: whether
    /// to save more host keys, for example.
    pub fn done(self) {
        self.questions.into_iter().for_each(|o| o.helper.say_no());
    }
}

impl Link {
    /// The login of another client that has asked its user something.
    pub fn login_elsewhere(&self, client: &ClientId) -> Option<Error> {
        let login = self.login.as_ref().filter(|login| login.has_asked())?;
        (login.who.0 != *client).then(|| Error::LoginElsewhere {
            client_id: login.who.0.clone(),
            client: login.kind,
        })
    }

    /// A user is in the middle of this login.
    pub fn asks_somebody(&self) -> bool {
        let login = self.login.as_ref();
        login.is_some_and(|login| login.has_asked() || login.touch.is_some())
    }

    fn update_the_clock(&self) {
        let waits = |login: &Login| !login.questions.is_empty() || login.touch.is_some();
        let stopped = self.login.as_ref().is_some_and(waits);
        self.master.stop_the_clock(stopped);
    }
}

impl Daemon {
    pub fn login_elsewhere(&self, host: &HostId, client: &ClientId) -> Option<Error> {
        self.links.get(host)?.login_elsewhere(client)
    }

    pub fn on_asked(&mut self, number: u64, asked: Asked, helper: Helper) {
        let with_token = |link: &Link| {
            let token = link.login.as_ref().map(|login| login.token.as_str());
            token == Some(asked.token.reveal())
        };
        let id = self.links.iter().find(|(_, link)| with_token(link));
        let Some(id) = id.map(|(id, _)| id.clone()) else {
            // Its login has just worked, and a late question must not end the connection.
            let has_asked = |link: &Link| {
                let master = link.master.pid();
                master.is_some_and(|pid| asked.asker.pids.contains(&pid))
            };
            if self.links.values().any(has_asked) {
                return helper.say_no();
            }
            // Of a login of a daemon before this one, that was killed. After a no, its ssh would
            // send an empty password. Without an answer, the helper ends that ssh.
            log("a login that is not ours asked something: no answer");
            return;
        };
        if asked.kind == "confirm" {
            // Whether to do something on the side, such as adding a key to the agent.
            log("ssh asked to confirm something that is not needed for the login: no");
            return helper.say_no();
        }
        let process = asked.asker.pids.first().copied().unwrap_or(0);
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        let first = link.master.pid();
        let Some(login) = &mut link.login else { return };
        let start = *login.asked.entry(process).or_insert_with(Instant::now);
        let until = start + LOGIN_LIMIT;
        if asked.kind == "none" {
            login.needs_somebody = true;
            login.touch = Some(Touch {
                number,
                until,
                _helper: helper,
            });
            link.update_the_clock();
            self.host(&id).touch_key = Some(question::key_to_touch(&asked.text));
            return;
        }
        let place = asked.asker.place_below(first);
        let leg = place.and_then(|place| login.way.legs.get(place));
        let question = question::sort(&asked.text, leg, &login.way);
        let named = leg.or(login.way.legs.first());
        self.last_number += 1;
        let prompt_id = PromptId(format!("p{}", self.last_number));
        let prompt = Prompt {
            id: prompt_id.clone(),
            action_id: login.who.1.clone(),
            host_id: id.clone(),
            login_host: named.map_or_else(|| id.0.as_str().into(), |leg| leg.label()),
            login_user: named.map_or("", |leg| &leg.settings.user).into(),
            from_proxy_command: leg.is_none().then_some(true),
            wrong_answer: !matches!(question, Question::NewHostKey { .. })
                && login.answered.contains(&(process, asked.text.clone())),
            question,
        };
        login.questions.push_back(Open {
            number,
            id: prompt_id,
            process,
            text: asked.text,
            prompt,
            helper,
            until,
        });
        let is_only_one = login.questions.len() == 1;
        link.update_the_clock();
        if !self.is_waited_for(&id) {
            log("a login has a question, but nobody is there to answer it");
            return self.cancel_login(&id, Connection::NeedsLogin, None);
        }
        log("a login asks a question");
        self.send_others_away(&id);
        // Else it comes when the ones before it have an answer.
        if is_only_one {
            self.show_question(&id);
        }
    }

    /// Whether the client that started the login is there and its action still waits.
    fn is_waited_for(&self, id: &HostId) -> bool {
        let Some(link) = self.links.get(id) else {
            return false;
        };
        let waits = |login: &Login| {
            self.clients.contains_key(&login.who.0)
                && (link.askers.contains(&login.who)
                    || link.stopper.as_ref() == Some(&login.who)
                    || self.opens_tunnel_for(&login.who))
        };
        link.login.as_ref().is_some_and(waits)
    }

    /// Shows the first question that is still open.
    fn show_question(&mut self, id: &HostId) {
        let Some(link) = self.links.get(id) else {
            return;
        };
        let Some(login) = &link.login else { return };
        let holder = Connection::LoggingIn {
            client_id: login.who.0.clone(),
            client: login.kind,
        };
        if let Some(open) = login.questions.front() {
            (self.prompts).push((login.who.0.clone(), open.prompt.clone()));
        }
        self.host(id).connection = holder;
    }

    /// The other clients do not have to wait for a user who may be away.
    fn send_others_away(&mut self, id: &HostId) {
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        let Some(who) = link.login.as_ref().map(|login| login.who.0.clone()) else {
            return;
        };
        let others = |askers: &mut Vec<Asker>| -> Vec<Asker> {
            askers.extract_if(.., |asker| asker.0 != who).collect()
        };
        let mut away = others(&mut link.askers);
        for tunnel in self.tunnels_that_run(id) {
            let Some(run) = self.runs.get_mut(&tunnel) else {
                continue;
            };
            let gone = others(&mut run.open_askers);
            if gone.is_empty() || !run.open_askers.is_empty() {
                away.extend(gone);
                continue;
            }
            away.extend(gone);
            match run.new {
                true => self.remove_tunnel(&tunnel),
                false => self.shut_tunnel(&tunnel, TunnelStatus::Stopped),
            }
        }
        for asker in away {
            if let Some(error) = self.login_elsewhere(id, &asker.0) {
                self.reply(asker, failed(error, ForeignText::default()));
            }
        }
    }

    pub fn on_answer(&mut self, client: &ClientId, prompt: &PromptId, answer: Answer) {
        let is_theirs = |link: &Link| {
            link.login.as_ref().is_some_and(|login| {
                let open = login.questions.front();
                login.who.0 == *client && open.is_some_and(|open| open.id == *prompt)
            })
        };
        let id = self.links.iter().find(|(_, link)| is_theirs(link));
        // Else the question is closed already.
        let Some(id) = id.map(|(id, _)| id.clone()) else {
            return;
        };
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        let Some(login) = &mut link.login else { return };
        let is_host_key = |open: &Open| matches!(open.prompt.question, Question::NewHostKey { .. });
        let asks_for_key = login.questions.front().is_some_and(is_host_key);
        let answer = match (answer, asks_for_key) {
            (Answer::TrustHostKey, true) => Secret::new("yes".into()),
            (Answer::Text { text }, false) => text,
            // Also an answer to another kind of question: "yes" is no password, and a text is
            // not a yes.
            _ => {
                let before = login.before.clone();
                return self.cancel_login(&id, before, None);
            }
        };
        if let Some(open) = login.questions.pop_front() {
            login.needs_somebody |= !asks_for_key;
            login.answered.push((open.process, open.text));
            open.helper.answer(answer);
        }
        link.update_the_clock();
        if login_asks(link) {
            self.show_question(&id);
        }
    }

    /// The connection to a helper is over: ssh has ended it, or it was killed.
    pub fn on_helper_gone(&mut self, number: u64) {
        let mut touched = None;
        for (id, link) in &mut self.links {
            let Some(login) = &mut link.login else {
                continue;
            };
            if (login.touch.as_ref()).is_some_and(|touch| touch.number == number) {
                login.touch = None;
                touched = Some(id.clone());
                link.update_the_clock();
            } else if login.questions.iter().any(|open| open.number == number) {
                // Nothing if ssh has ended. Else it would now send an empty password. Either
                // way its thread reports the end.
                link.master.begin_close();
                login.questions.retain(|open| open.number != number);
            }
        }
        if let Some(id) = touched {
            self.host(&id).touch_key = None;
        }
    }

    /// Of a client that has left. A login that has not asked anything goes on without it.
    pub fn cancel_logins_of(&mut self, client: &ClientId) {
        let theirs = |link: &Link| {
            let login = link.login.as_ref();
            login.is_some_and(|login| {
                login.who.0 == *client && (login.has_asked() || login.touch.is_some())
            })
        };
        self.cancel_where(theirs, None);
    }

    /// The ones that a server ends about now.
    pub fn end_late_logins(&mut self) {
        self.cancel_where(
            |link| link.login.as_ref().is_some_and(Login::is_late),
            Some(true),
        );
    }

    /// The action that started it has ended, so its questions have nowhere to go.
    pub fn cancel_login_without_action(&mut self, id: &HostId) {
        let has_asked = |link: &Link| link.login.as_ref().is_some_and(Login::has_asked);
        if self.links.get(id).is_some_and(has_asked) && !self.is_waited_for(id) {
            let before = |link: &Link| Some(link.login.as_ref()?.before.clone());
            if let Some(before) = self.links.get(id).and_then(before) {
                self.cancel_login(id, before, None);
            }
        }
    }

    fn cancel_where(&mut self, wanted: impl Fn(&Link) -> bool, timed_out: Option<bool>) {
        let found: Vec<_> = (self.links.iter())
            .filter(|(_, link)| wanted(link))
            .filter_map(|(id, link)| Some((id.clone(), link.login.as_ref()?.before.clone())))
            .collect();
        for (id, before) in found {
            self.cancel_login(&id, before, timed_out);
        }
    }

    /// [`Daemon::end_link`] kills it before the helpers are dropped.
    fn cancel_login(&mut self, id: &HostId, connection: Connection, timed_out: Option<bool>) {
        log(match timed_out {
            Some(true) => "a question was open for too long: login cancelled",
            _ => "login cancelled",
        });
        let outcome = failed(Error::LoginCancelled { timed_out }, ForeignText::default());
        self.end_link(id, connection, &outcome);
    }
}

fn login_asks(link: &Link) -> bool {
    let login = link.login.as_ref();
    login.is_some_and(|login| !login.questions.is_empty())
}
