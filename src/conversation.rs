//! The conversation loop: a committed transcript goes to the selected LLM with
//! the session history, the reply is shown as it streams and read aloud
//! sentence by sentence.
//!
//! - An empty transcript is not sent; an empty reply is not read.
//! - An LLM error or timeout shows a readable message, and nothing is read.
//! - A new transcript while a reply is in flight, a barge-in or Stop interrupt
//!   the reply: the request is aborted and the sound cut. The part of the reply
//!   already received stays in the history, so that the LLM knows where it was
//!   interrupted. The same holds when the stream fails or times out midway.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::config::LlmEngine;
use crate::http::{Abort, FetchError};
use crate::llm::{self, LlmError, Message};
use crate::timer::Timeout;
use crate::tts::{SentenceSplitter, Speaker};

/// Who a line of the transcript is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    User,
    Assistant,
    Error,
}

/// One line of the on-screen transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub who: Who,
    pub text: String,
    /// For a reply: the engine and model that wrote it.
    pub detail: String,
}

/// The reactive part of the conversation, shown by the page.
#[derive(Clone, Copy)]
pub struct ConversationSignals {
    pub lines: RwSignal<Vec<Line>>,
    /// True while an LLM request is in flight.
    pub thinking: RwSignal<bool>,
    /// True while a reply is in flight or being read.
    pub busy: RwSignal<bool>,
}

impl ConversationSignals {
    pub fn new() -> Self {
        Self {
            lines: RwSignal::new(Vec::new()),
            thinking: RwSignal::new(false),
            busy: RwSignal::new(false),
        }
    }
}

/// What a turn needs from the configuration.
pub struct TurnRequest {
    pub engine: Option<LlmEngine>,
    pub system_prompt: String,
    pub timeout_secs: u32,
}

pub struct Conversation {
    signals: ConversationSignals,
    history: RefCell<Vec<Message>>,
    /// Incremented by every new turn and interruption: a stale task ignores its result.
    turn: Cell<u32>,
    abort: RefCell<Option<Rc<Abort>>>,
    timeout: RefCell<Option<Timeout>>,
    timed_out: Cell<bool>,
    /// The reply received so far for the current turn.
    partial: RefCell<String>,
    speaker: RefCell<Option<Rc<Speaker>>>,
}

/// Appended to a reply cut before its end, on screen and in the history.
const CUT_MARK: &str = " […interrompu]";

/// The history entry for a reply cut before its end: what was received, marked
/// as cut, or nothing when nothing came.
fn cut_reply(partial: &str) -> Option<Message> {
    let partial = partial.trim_end();
    (!partial.trim().is_empty()).then(|| Message::assistant(format!("{partial}{CUT_MARK}")))
}

fn push_line(signals: ConversationSignals, who: Who, text: String, detail: String) -> usize {
    let mut index = 0;
    signals.lines.update(|lines| {
        lines.push(Line { who, text, detail });
        index = lines.len() - 1;
    });
    index
}

impl Conversation {
    pub fn new(signals: ConversationSignals) -> Rc<Self> {
        let conversation = Rc::new(Self {
            signals,
            history: RefCell::new(Vec::new()),
            turn: Cell::new(0),
            abort: RefCell::new(None),
            timeout: RefCell::new(None),
            timed_out: Cell::new(false),
            partial: RefCell::new(String::new()),
            speaker: RefCell::new(None),
        });
        Self::watch(&conversation);
        conversation
    }

    /// Refreshes `busy` four times a second (the end of the sound has no event here).
    fn watch(this: &Rc<Self>) {
        let weak = Rc::downgrade(this);
        let _ = Timeout::new(250, move || {
            if let Some(conversation) = weak.upgrade() {
                let busy = conversation.is_busy();
                if conversation.signals.busy.get_untracked() != busy {
                    conversation.signals.busy.set(busy);
                }
                Self::watch(&conversation);
            }
        });
    }

    pub fn set_speaker(&self, speaker: Rc<Speaker>) {
        *self.speaker.borrow_mut() = Some(speaker);
    }

    pub fn speaker(&self) -> Option<Rc<Speaker>> {
        self.speaker.borrow().clone()
    }

    /// A new session: empty history and transcript.
    pub fn reset(&self) {
        self.interrupt();
        self.history.borrow_mut().clear();
        self.partial.borrow_mut().clear();
        self.signals.lines.set(Vec::new());
    }

    /// True while a reply is requested or being read.
    pub fn is_busy(&self) -> bool {
        self.signals.thinking.get_untracked()
            || self
                .speaker
                .borrow()
                .as_ref()
                .is_some_and(|speaker| speaker.is_active())
    }

    /// Cuts the current reply: aborts the request, stops the sound, and keeps
    /// what was already received in the history.
    pub fn interrupt(&self) {
        self.turn.set(self.turn.get().wrapping_add(1));
        if let Some(abort) = self.abort.borrow_mut().take() {
            abort.abort();
        }
        if let Some(timeout) = self.timeout.borrow_mut().take() {
            timeout.cancel();
        }
        if let Some(speaker) = self.speaker.borrow().as_ref() {
            speaker.stop();
        }
        let partial = std::mem::take(&mut *self.partial.borrow_mut());
        if self.signals.thinking.get_untracked() {
            match cut_reply(&partial) {
                None => {
                    // Nothing came yet: drop the empty reply line.
                    self.signals.lines.update(|lines| {
                        if lines
                            .last()
                            .is_some_and(|line| line.who == Who::Assistant && line.text.is_empty())
                        {
                            lines.pop();
                        }
                    });
                }
                Some(message) => {
                    self.history.borrow_mut().push(message);
                    self.signals.lines.update(|lines| {
                        if let Some(line) = lines.iter_mut().rev().find(|l| l.who == Who::Assistant)
                        {
                            line.text.push_str(CUT_MARK);
                        }
                    });
                }
            }
        }
        self.signals.thinking.set(false);
    }

    /// The user said `text`: interrupts the reply in flight, then asks the LLM.
    pub fn user_said(self: &Rc<Self>, text: String, request: TurnRequest) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.interrupt();
        push_line(self.signals, Who::User, text.clone(), String::new());
        self.history.borrow_mut().push(Message::user(text));
        let Some(engine) = request.engine.clone() else {
            push_line(
                self.signals,
                Who::Error,
                "Aucun moteur LLM configuré : ajoute une entrée dans local/config.local.json."
                    .to_owned(),
                String::new(),
            );
            return;
        };
        let conversation = Rc::clone(self);
        spawn_local(async move { conversation.reply(engine, request).await });
    }

    async fn reply(self: Rc<Self>, engine: LlmEngine, request: TurnRequest) {
        let turn = self.turn.get();
        let Some(abort) = Abort::new().map(Rc::new) else {
            return;
        };
        *self.abort.borrow_mut() = Some(Rc::clone(&abort));
        self.timed_out.set(false);
        self.signals.thinking.set(true);
        let weak = Rc::downgrade(&self);
        *self.timeout.borrow_mut() = Timeout::new(request.timeout_secs * 1_000, move || {
            if let Some(conversation) = weak.upgrade()
                && conversation.turn.get() == turn
            {
                conversation.timed_out.set(true);
                if let Some(abort) = conversation.abort.borrow().as_ref() {
                    abort.abort();
                }
            }
        });
        let history = self.history.borrow().clone();
        let detail = format!("{} · {}", engine.display_label(), engine.model);
        let signals = self.signals;
        let line = push_line(signals, Who::Assistant, String::new(), detail);
        let speaker = self.speaker();
        let mut splitter = SentenceSplitter::default();
        let result = llm::complete(&engine, &request.system_prompt, &history, &abort, |delta| {
            if self.turn.get() != turn {
                return;
            }
            self.partial.borrow_mut().push_str(delta);
            signals.lines.update(|lines| {
                if let Some(entry) = lines.get_mut(line) {
                    entry.text.push_str(delta);
                }
            });
            if let Some(speaker) = speaker.as_ref() {
                for sentence in splitter.push(delta) {
                    speaker.say(sentence);
                }
            }
        })
        .await;
        if self.turn.get() != turn {
            // Interrupted: `interrupt` already handled the history and the sound.
            return;
        }
        self.abort.borrow_mut().take();
        if let Some(timeout) = self.timeout.borrow_mut().take() {
            timeout.cancel();
        }
        self.signals.thinking.set(false);
        let partial = std::mem::take(&mut *self.partial.borrow_mut());
        match result {
            Ok(reply) if reply.trim().is_empty() => {
                remove_line(signals, line);
                push_line(
                    signals,
                    Who::Error,
                    "Réponse vide du LLM : rien n'est lu.".to_owned(),
                    String::new(),
                );
            }
            Ok(reply) => {
                if let Some(speaker) = speaker.as_ref()
                    && let Some(rest) = splitter.flush()
                {
                    speaker.say(rest);
                }
                self.history.borrow_mut().push(Message::assistant(reply));
            }
            Err(error) => {
                if let Some(speaker) = speaker.as_ref() {
                    speaker.stop();
                }
                // Like an interruption (D-2026-12-03-18): the part already
                // shown and heard stays in the history, marked as cut.
                match cut_reply(&partial) {
                    None => remove_line(signals, line),
                    Some(message) => {
                        self.history.borrow_mut().push(message);
                        signals.lines.update(|lines| {
                            if let Some(entry) = lines.get_mut(line) {
                                entry.text.push_str(CUT_MARK);
                            }
                        });
                    }
                }
                let message = match error {
                    LlmError::Fetch(FetchError::Aborted) if self.timed_out.get() => format!(
                        "LLM : pas de réponse complète en {} s (délai dépassé).",
                        request.timeout_secs
                    ),
                    other => format!("LLM ({}) : {other}", engine.completions_url()),
                };
                push_line(signals, Who::Error, message, String::new());
            }
        }
    }
}

fn remove_line(signals: ConversationSignals, index: usize) {
    signals.lines.update(|lines| {
        if index < lines.len() {
            lines.remove(index);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_reply_keeps_what_came_marked_as_cut() {
        assert_eq!(
            cut_reply("Paris est la capitale de "),
            Some(Message::assistant("Paris est la capitale de […interrompu]"))
        );
    }

    #[test]
    fn nothing_received_leaves_no_history_entry() {
        assert_eq!(cut_reply(""), None);
        assert_eq!(cut_reply("  \n"), None);
    }
}
