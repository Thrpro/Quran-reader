//! Follows a reciter who may start anywhere: first finds the place, then
//! tracks word by word, and finds the place again after a jump.
use crate::{
    listener::{Activity, Phoneme},
    locate::{Located, Locator},
    reference::Reference,
    tracker::{Event, Tracker},
};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum Followed {
    /// The reciter's place was found: they began at this word.
    Located { word: usize },
    /// A judgement or movement from the tracker.
    Event(Event),
}

pub struct Follower {
    reference: Arc<Reference>,
    locator: Arc<Locator>,
    /// A word near where the reader is looking, preferred among equal matches.
    near: Option<usize>,
    tracker: Option<Tracker>,
    /// Recent confident phonemes, for locating.
    recent: Vec<Phoneme>,
    /// Phonemes heard since the tracker was last lost.
    since_lost: usize,
}

/// Phonemes kept for locating: enough for several ayahs.
const RECENT: usize = 90;
/// While lost, try to locate again after this many new phonemes.
const RELOCATE_EVERY: usize = 12;

impl Follower {
    pub fn new(reference: Arc<Reference>, locator: Arc<Locator>, near: Option<usize>) -> Self {
        Self {
            reference,
            locator,
            near,
            tracker: None,
            recent: Vec::new(),
            since_lost: 0,
        }
    }

    pub fn tracker(&mut self) -> Option<&mut Tracker> {
        self.tracker.as_mut()
    }

    fn start_at(
        &mut self,
        word: usize,
        heard_from: usize,
        voiced: &[Activity],
        now: u32,
        out: &mut Vec<Followed>,
    ) {
        let mut tracker = Tracker::located(&self.reference, word, self.reference.words.len());
        out.push(Followed::Located { word });
        let backlog: Vec<Phoneme> = self.recent[heard_from.min(self.recent.len())..].to_vec();
        out.extend(
            tracker
                .push(&backlog, voiced, now)
                .into_iter()
                .map(Followed::Event),
        );
        self.tracker = Some(tracker);
        self.since_lost = 0;
    }

    pub fn push(&mut self, heard: &[Phoneme], voiced: &[Activity], now: u32) -> Vec<Followed> {
        let mut out = Vec::new();
        let fresh: Vec<Phoneme> = heard.iter().filter(|p| p.conf >= 0.3).copied().collect();
        self.recent.extend_from_slice(&fresh);
        if self.recent.len() > RECENT {
            self.recent.drain(..self.recent.len() - RECENT);
        }
        let Some(tracker) = &mut self.tracker else {
            // Still looking for the place.
            if !fresh.is_empty() {
                let ids: Vec<u8> = self.recent.iter().map(|p| p.id).collect();
                if let Located::Found { word, heard_from } = self.locator.locate(&ids, self.near) {
                    self.start_at(word, heard_from, voiced, now, &mut out);
                }
            }
            return out;
        };
        out.extend(
            tracker
                .push(heard, voiced, now)
                .into_iter()
                .map(Followed::Event),
        );
        if tracker.is_lost() {
            self.since_lost += fresh.len();
            if self.since_lost >= RELOCATE_EVERY {
                self.since_lost = 0;
                let position = tracker.position();
                // Only the audio heard since getting lost says where they went.
                let window = self.recent.len().min(40);
                let tail: Vec<u8> = self.recent[self.recent.len() - window..]
                    .iter()
                    .map(|p| p.id)
                    .collect();
                if let Located::Found { word, heard_from } =
                    self.locator.locate(&tail, Some(position))
                    && word.abs_diff(position) > 3
                {
                    let offset = self.recent.len() - window + heard_from;
                    // The reciter jumped elsewhere: flags just before it were
                    // not mistakes. Going back nearby to repeat keeps them.
                    if word.abs_diff(position) > 20 {
                        out.extend(tracker.withdraw_doubtful().into_iter().map(Followed::Event));
                    }
                    self.near = Some(word);
                    self.start_at(word, offset, voiced, now, &mut out);
                }
            }
        } else {
            self.since_lost = 0;
        }
        out
    }

    pub fn hint(&mut self) -> Vec<Followed> {
        self.tracker
            .as_mut()
            .map(|t| t.hint().into_iter().map(Followed::Event).collect())
            .unwrap_or_default()
    }
}
