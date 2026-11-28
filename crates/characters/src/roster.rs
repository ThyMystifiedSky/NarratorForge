//! Keeping one cast across many replies, so that "the little woman" in one passage and the
//! "Witch of the North" in the next stay one character.

use crate::attribution::{CharacterNote, KnownCharacter, Reply, resolve};

const MAX_ALIASES: usize = 24;

/// Words that point at whoever happens to be near, so they must never name one character.
const NOT_NAMES: &[&str] = &[
    "he",
    "she",
    "they",
    "it",
    "i",
    "you",
    "we",
    "him",
    "her",
    "them",
    "man",
    "woman",
    "girl",
    "boy",
    "child",
    "voice",
    "stranger",
    "someone",
    "one",
    "another",
    "other",
    "others",
    "friend",
    "new friend",
    "first man",
    "second man",
    "third man",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub known: KnownCharacter,
    pub description: String,
    /// Added or altered since the roster was made.
    pub changed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Roster {
    pub members: Vec<Member>,
}

/// Who a reply says speaks one quote, as a position in the roster.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speaker {
    pub quote: usize,
    pub member: Option<usize>,
    pub confidence: f64,
}

fn distinctive(alias: &str) -> bool {
    let lower = alias.to_lowercase();
    let bare = ["the ", "a ", "an "]
        .iter()
        .find_map(|article| lower.strip_prefix(article))
        .unwrap_or(&lower);
    !NOT_NAMES.contains(&bare)
}

impl Roster {
    pub fn new(members: impl IntoIterator<Item = (KnownCharacter, String)>) -> Self {
        Self {
            members: members
                .into_iter()
                .map(|(known, description)| Member {
                    known,
                    description,
                    changed: false,
                })
                .collect(),
        }
    }

    pub fn known(&self) -> Vec<KnownCharacter> {
        self.members.iter().map(|m| m.known.clone()).collect()
    }

    fn find(&self, name: &str) -> Option<usize> {
        resolve(name, &self.known())
    }

    /// Adds what a note says to a member, without taking a name that means someone else.
    fn learn(&mut self, at: usize, note: &CharacterNote) {
        for alias in std::iter::once(&note.name).chain(&note.aliases) {
            if distinctive(alias)
                && self.find(alias).is_none()
                && self.members[at].known.aliases.len() < MAX_ALIASES
            {
                self.members[at].known.aliases.push(alias.clone());
                self.members[at].changed = true;
            }
        }
        if self.members[at].description.is_empty() && !note.description.is_empty() {
            self.members[at].description.clone_from(&note.description);
            self.members[at].changed = true;
        }
    }

    fn join(&mut self, name: &str, note: Option<&CharacterNote>) -> usize {
        let at = self.members.len();
        self.members.push(Member {
            known: KnownCharacter {
                name: name.to_string(),
                aliases: Vec::new(),
            },
            description: String::new(),
            changed: true,
        });
        if let Some(note) = note {
            self.learn(at, note);
        }
        at
    }

    /// Takes in one reply. Only characters who speak are added to the cast.
    pub fn absorb(&mut self, reply: &Reply) -> Vec<Speaker> {
        let names = |note: &CharacterNote| {
            std::iter::once(note.name.to_lowercase())
                .chain(note.aliases.iter().map(|a| a.to_lowercase()))
                .collect::<Vec<_>>()
        };
        let speakers = reply
            .attributions
            .iter()
            .map(|a| {
                let member = a.speaker.as_ref().map(|name| {
                    let note = reply
                        .characters
                        .iter()
                        .find(|n| names(n).contains(&name.to_lowercase()));
                    // The speaker's name, or any other name the note gives them.
                    let found = self.find(name).or_else(|| {
                        note.and_then(|n| {
                            std::iter::once(&n.name)
                                .chain(&n.aliases)
                                .filter(|other| distinctive(other))
                                .find_map(|other| self.find(other))
                        })
                    });
                    match found {
                        Some(at) => {
                            if let Some(note) = note {
                                self.learn(at, note);
                            }
                            at
                        }
                        None => self.join(name, note),
                    }
                });
                Speaker {
                    quote: a.quote,
                    member,
                    confidence: a.confidence,
                }
            })
            .collect();
        for note in &reply.characters {
            if let Some(at) = self.find(&note.name) {
                self.learn(at, note);
            }
        }
        speakers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Attribution;

    fn reply(speakers: &[Option<&str>], notes: &[(&str, &[&str], &str)]) -> Reply {
        Reply {
            attributions: speakers
                .iter()
                .enumerate()
                .map(|(quote, name)| Attribution {
                    quote,
                    speaker: name.map(String::from),
                    confidence: 0.9,
                })
                .collect(),
            characters: notes
                .iter()
                .map(|(name, aliases, description)| CharacterNote {
                    name: (*name).into(),
                    aliases: aliases.iter().map(|a| (*a).into()).collect(),
                    description: (*description).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn speakers_join_once_and_are_found_again_by_other_names() {
        let mut roster = Roster::default();
        let first = roster.absorb(&reply(
            &[Some("the little woman"), None, Some("Dorothy")],
            &[
                (
                    "the little woman",
                    &["Witch of the North", "she"],
                    "Old and kind.",
                ),
                ("Toto", &[], "A dog who does not speak."),
            ],
        ));
        assert_eq!(
            first.iter().map(|s| s.member).collect::<Vec<_>>(),
            [Some(0), None, Some(1)]
        );
        assert_eq!(roster.members.len(), 2, "silent characters are not added");
        assert_eq!(roster.members[0].known.aliases, ["Witch of the North"]);
        assert_eq!(roster.members[0].description, "Old and kind.");

        let second = roster.absorb(&reply(&[Some("Witch of the North")], &[]));
        assert_eq!(second[0].member, Some(0));
        assert_eq!(roster.members.len(), 2);
    }

    // Seen from a real model on a real book.
    #[test]
    fn words_that_only_point_at_someone_are_never_kept_as_names() {
        let mut roster = Roster::default();
        roster.absorb(&reply(
            &[Some("the Munchkins")],
            &[(
                "the Munchkins",
                &[
                    "one",
                    "another",
                    "the third man",
                    "new friend",
                    "one of the Munchkins",
                ],
                "",
            )],
        ));
        assert_eq!(roster.members[0].known.aliases, ["one of the Munchkins"]);
    }

    #[test]
    fn existing_members_are_unchanged_unless_something_new_is_learned() {
        let known = |name: &str, aliases: &[&str]| KnownCharacter {
            name: name.into(),
            aliases: aliases.iter().map(|a| (*a).into()).collect(),
        };
        let mut roster = Roster::new([
            (known("Dorothy", &[]), "A girl from Kansas.".to_string()),
            (known("Aunt Em", &["Em"]), String::new()),
        ]);
        // A note cannot take a name that already means someone else, or overwrite a description.
        let speakers = roster.absorb(&reply(
            &[Some("Dorothy")],
            &[("Dorothy", &["Em", "the girl"], "Someone else entirely.")],
        ));
        assert_eq!(speakers[0].member, Some(0));
        assert!(roster.members.iter().all(|m| !m.changed));
        assert_eq!(roster.members[0].description, "A girl from Kansas.");
    }
}
