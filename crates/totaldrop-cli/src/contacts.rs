// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Saved-contacts CLI commands (`#38`): `list`, `show`, `delete`, `block`,
//! and `rename`.
//!
//! Every untrusted string (contact petnames, IDs, user queries) is rendered
//! through `totaldrop_l10n::reveal_controls` before writing to stdout/stderr.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use totaldrop_core::contact::{
    ContactError, ContactStore, StoreKey, default_key_path_for, load_store_key,
};
use totaldrop_l10n::{Arg, Strings, reveal_controls as visible};

/// Actions under `totaldrop contacts`.
#[derive(Subcommand)]
pub(crate) enum ContactsAction {
    /// List saved contacts.
    List,
    /// Show details for a saved contact.
    Show {
        /// Saved contact name or ID prefix.
        contact: String,
    },
    /// Delete a saved contact and erase its keys.
    Delete {
        /// Saved contact name or ID prefix.
        contact: String,
    },
    /// Block a saved contact and erase its keys.
    Block {
        /// Saved contact name or ID prefix.
        contact: String,
    },
    /// Rename a saved contact.
    Rename {
        /// Saved contact name or ID prefix.
        contact: String,
        /// New local name for the contact.
        new_name: String,
    },
}

/// Default on-disk path for the encrypted saved-contacts store.
pub(crate) fn default_contacts_path() -> Option<PathBuf> {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .map(|d| d.join("totaldrop").join("contacts.tdc"))
}

fn resolve_store_path(explicit: Option<PathBuf>) -> Option<PathBuf> {
    explicit.or_else(default_contacts_path)
}

fn open_store_readonly(path: &Path) -> Result<Option<ContactStore>, ContactError> {
    if !path.exists() {
        return Ok(None);
    }
    let key_path = default_key_path_for(path);
    let key = load_store_key(&key_path)?;
    ContactStore::load(path, &key).map(Some)
}

fn open_existing_store_for_update(path: &Path) -> Result<(ContactStore, StoreKey), ContactError> {
    if !path.exists() {
        return Err(ContactError::NotFound);
    }
    let key_path = default_key_path_for(path);
    let key = load_store_key(&key_path)?;
    let store = ContactStore::load(path, &key)?;
    Ok((store, key))
}

fn print_contact_error(s: &Strings, err: &ContactError, query: &str, out: &mut impl Write) {
    let safe_query = visible(query);
    let msg = match err {
        ContactError::NotFound => s.get("cliContactNotFound", &[("name", Arg::Text(&safe_query))]),
        ContactError::Ambiguous => {
            s.get("cliContactAmbiguous", &[("name", Arg::Text(&safe_query))])
        }
        ContactError::Blocked => s.get("cliContactBlockedErr", &[]),
        ContactError::Petname(_) => s.get("cliContactInvalidName", &[]),
        ContactError::ConfusablePetname(_) => s.get("cliContactConfusable", &[]),
        ContactError::StoreCorrupted | ContactError::Io(_) => s.get("cliErrStorage", &[]),
        _ => s.get("cliErrContactAuth", &[]),
    };
    let _ = writeln!(out, "totaldrop: {msg}");
}

/// Run `totaldrop contacts <action>`.
pub(crate) fn run(s: &Strings, contacts_file: Option<PathBuf>, action: ContactsAction) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    let mut stderr = std::io::stderr().lock();
    run_with_io(s, contacts_file, action, &mut stdout, &mut stderr)
}

pub(crate) fn run_with_io(
    s: &Strings,
    contacts_file: Option<PathBuf>,
    action: ContactsAction,
    out: &mut impl Write,
    err: &mut impl Write,
) -> ExitCode {
    let Some(path) = resolve_store_path(contacts_file) else {
        let _ = writeln!(err, "totaldrop: {}", s.get("cliErrStorage", &[]));
        return ExitCode::FAILURE;
    };

    match action {
        ContactsAction::List => {
            let store = match open_store_readonly(&path) {
                Ok(Some(st)) => st,
                Ok(None) => {
                    let _ = writeln!(out, "{}", s.get("cliContactsEmpty", &[]));
                    return ExitCode::SUCCESS;
                }
                Err(e) => {
                    print_contact_error(s, &e, "", err);
                    return ExitCode::FAILURE;
                }
            };
            if store.contacts().is_empty() {
                let _ = writeln!(out, "{}", s.get("cliContactsEmpty", &[]));
                return ExitCode::SUCCESS;
            }
            for c in store.contacts() {
                let rec = c.record();
                let _ = writeln!(
                    out,
                    "{}  {}  {}",
                    visible(&rec.id.short_hex()),
                    visible(&rec.petname),
                    rec.trust_policy.as_str(),
                );
            }
            ExitCode::SUCCESS
        }
        ContactsAction::Show { contact } => {
            let store = match open_store_readonly(&path) {
                Ok(Some(st)) => st,
                Ok(None) => {
                    print_contact_error(s, &ContactError::NotFound, &contact, err);
                    return ExitCode::FAILURE;
                }
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            let entry = match store.resolve_contact(&contact) {
                Ok(c) => c,
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            let rec = entry.record();
            let _ = writeln!(out, "name:    {}", visible(&rec.petname));
            let _ = writeln!(out, "id:      {}", visible(&rec.id.to_hex()));
            let _ = writeln!(out, "kind:    device");
            let _ = writeln!(out, "trust:   {}", rec.trust_policy.as_str());
            let _ = writeln!(out, "created: {}", rec.created_at_utc);
            ExitCode::SUCCESS
        }
        ContactsAction::Delete { contact } => {
            let (mut store, key) = match open_existing_store_for_update(&path) {
                Ok(pair) => pair,
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            let (id, name) = match store.resolve_contact(&contact) {
                Ok(c) => (c.record().id, c.record().petname.clone()),
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            store.delete_contact(&id);
            if let Err(e) = store.save(&path, &key) {
                print_contact_error(s, &e, &contact, err);
                return ExitCode::FAILURE;
            }
            let safe_name = visible(&name);
            let _ = writeln!(
                out,
                "{}",
                s.get("cliContactDeleted", &[("name", Arg::Text(&safe_name))])
            );
            ExitCode::SUCCESS
        }
        ContactsAction::Block { contact } => {
            let (mut store, key) = match open_existing_store_for_update(&path) {
                Ok(pair) => pair,
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            let (id, name) = match store.resolve_contact(&contact) {
                Ok(c) => (c.record().id, c.record().petname.clone()),
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            store.block_contact(&id);
            if let Err(e) = store.save(&path, &key) {
                print_contact_error(s, &e, &contact, err);
                return ExitCode::FAILURE;
            }
            let safe_name = visible(&name);
            let _ = writeln!(
                out,
                "{}",
                s.get("cliContactBlocked", &[("name", Arg::Text(&safe_name))])
            );
            ExitCode::SUCCESS
        }
        ContactsAction::Rename { contact, new_name } => {
            let (mut store, key) = match open_existing_store_for_update(&path) {
                Ok(pair) => pair,
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            let id = match store.resolve_contact(&contact) {
                Ok(c) => c.record().id,
                Err(e) => {
                    print_contact_error(s, &e, &contact, err);
                    return ExitCode::FAILURE;
                }
            };
            let updated = match store.rename_contact(&id, &new_name) {
                Ok(n) => n,
                Err(e) => {
                    print_contact_error(s, &e, &new_name, err);
                    return ExitCode::FAILURE;
                }
            };
            if let Err(e) = store.save(&path, &key) {
                print_contact_error(s, &e, &contact, err);
                return ExitCode::FAILURE;
            }
            let safe_name = visible(&updated);
            let _ = writeln!(
                out,
                "{}",
                s.get("cliContactRenamed", &[("name", Arg::Text(&safe_name))])
            );
            ExitCode::SUCCESS
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use totaldrop_core::contact::{load_or_create_store_key, pair_contact};
    use totaldrop_core::pairing::issue_certificate;
    use totaldrop_l10n::{Domain, Strings};
    use totaldrop_proto::contact::TrustPolicy;

    fn en() -> Strings {
        Strings::new(
            Domain::Cli,
            &[totaldrop_l10n::locale::parse("en").unwrap()],
            None,
        )
    }

    #[test]
    fn cli_contacts_list_show_rename_block_and_delete() {
        let dir = std::env::temp_dir().join(format!("td-cli-contacts-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("contacts.tdc");
        let s = en();

        // Empty store lists localized empty message.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_with_io(
            &s,
            Some(store_path.clone()),
            ContactsAction::List,
            &mut out,
            &mut err,
        );
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(String::from_utf8(out).unwrap().trim(), "No saved contacts.");

        // Populate encrypted store with Bob and Charlie.
        let key = load_or_create_store_key(&default_key_path_for(&store_path)).unwrap();
        let mut store = ContactStore::generate().unwrap();
        let other_b = ContactStore::generate().unwrap();
        let other_c = ContactStore::generate().unwrap();
        let (bob, _) = pair_contact(
            &issue_certificate(other_b.own_keys()),
            &[1; 64],
            &[2; 32],
            "Bob",
            TrustPolicy::Ask,
            1_760_000_000,
            &[],
        )
        .unwrap();
        let (charlie, _) = pair_contact(
            &issue_certificate(other_c.own_keys()),
            &[3; 64],
            &[4; 32],
            "Charlie",
            TrustPolicy::AutoAccept,
            1_760_000_000,
            &["Bob".into()],
        )
        .unwrap();
        store.add_contact(bob).unwrap();
        store.add_contact(charlie).unwrap();
        store.save(&store_path, &key).unwrap();

        // List prints both contacts.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::List,
                &mut out,
                &mut err
            ),
            ExitCode::SUCCESS
        );
        let listed = String::from_utf8(out).unwrap();
        assert!(listed.contains("Bob") && listed.contains("Charlie"));

        // Show works by petname.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::Show {
                    contact: "Bob".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::SUCCESS
        );
        assert!(String::from_utf8(out).unwrap().contains("trust:   ask"));

        // Rename rejects homoglyph of Charlie and Bidi control chars.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::Rename {
                    contact: "Bob".into(),
                    new_name: "Char1ie".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::FAILURE
        );
        assert!(String::from_utf8(err).unwrap().contains("too similar"));

        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::Rename {
                    contact: "Bob".into(),
                    new_name: "Bob\u{202E}Evil".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::FAILURE
        );
        assert!(String::from_utf8(err).unwrap().contains("not allowed"));

        // Rename succeeds to clean name.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::Rename {
                    contact: "Bob".into(),
                    new_name: "Robert".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::SUCCESS
        );
        assert!(String::from_utf8(out).unwrap().contains("Robert"));

        // Block Charlie, delete Robert.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::Block {
                    contact: "Charlie".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::SUCCESS
        );
        assert!(String::from_utf8(out).unwrap().contains("Blocked"));

        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(store_path.clone()),
                ContactsAction::Delete {
                    contact: "Robert".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::SUCCESS
        );
        assert!(String::from_utf8(out).unwrap().contains("Deleted"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readonly_and_missing_store_commands_never_create_key_and_report_storage_error() {
        let dir =
            std::env::temp_dir().join(format!("td-cli-contacts-nokey-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = en();
        let storage_msg = s.get("cliErrStorage", &[]);

        // 1. Key-detached garbage store: `list` and `show` fail with cliErrStorage
        // and MUST NOT create `garbage.tdc.key`.
        let garbage = dir.join("garbage.tdc");
        let garbage_key = default_key_path_for(&garbage);
        std::fs::write(&garbage, b"not a valid contact store at all!!!").unwrap();

        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(garbage.clone()),
                ContactsAction::List,
                &mut out,
                &mut err,
            ),
            ExitCode::FAILURE
        );
        assert!(
            String::from_utf8(err).unwrap().contains(&storage_msg),
            "expected cliErrStorage message"
        );
        assert!(
            !garbage_key.exists(),
            "contacts list must not create a .key file"
        );

        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_with_io(
                &s,
                Some(garbage.clone()),
                ContactsAction::Show {
                    contact: "Alice".into(),
                },
                &mut out,
                &mut err,
            ),
            ExitCode::FAILURE
        );
        assert!(String::from_utf8(err).unwrap().contains(&storage_msg));
        assert!(
            !garbage_key.exists(),
            "contacts show must not create a .key file"
        );

        // 2. Nonexistent store: `delete`, `block`, `rename` return NotFound
        // and MUST NOT create `missing.tdc.key`.
        let missing = dir.join("missing.tdc");
        let missing_key = default_key_path_for(&missing);
        for action in [
            ContactsAction::Delete {
                contact: "unknown1234".into(),
            },
            ContactsAction::Block {
                contact: "unknown1234".into(),
            },
            ContactsAction::Rename {
                contact: "unknown1234".into(),
                new_name: "NewName".into(),
            },
        ] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(
                run_with_io(&s, Some(missing.clone()), action, &mut out, &mut err),
                ExitCode::FAILURE
            );
            assert!(
                String::from_utf8(err)
                    .unwrap()
                    .contains("No saved contact matches unknown1234.")
            );
            assert!(
                !missing_key.exists(),
                "mutating command on nonexistent store must not create .key"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
