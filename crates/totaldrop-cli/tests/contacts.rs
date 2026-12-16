// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Binary CLI integration tests for saved contacts (`#38`).

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

use totaldrop_core::contact::{
    ContactStore, default_key_path_for, load_or_create_store_key, pair_contact,
};
use totaldrop_core::pairing::issue_certificate;
use totaldrop_proto::contact::TrustPolicy;

fn run_cli(args: &[&str], contacts_file: &Path, locale: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .args(args)
        .env_remove("TOTALDROP_SERVER")
        .env_remove("TOTALDROP_RELAY")
        .env_remove("TOTALDROP_STUN")
        .env_remove("LANGUAGE")
        .env_remove("LANG")
        .env("LC_ALL", locale)
        .env("TOTALDROP_CONTACTS_FILE", contacts_file)
        .output()
        .unwrap()
}

fn seed_store(store_path: &Path) -> (String, String) {
    let key = load_or_create_store_key(&default_key_path_for(store_path)).unwrap();
    let mut store = ContactStore::generate().unwrap();
    let alice = ContactStore::generate().unwrap();
    let bob = ContactStore::generate().unwrap();

    let (c_alice, _) = pair_contact(
        &issue_certificate(alice.own_keys()),
        &[0x11; 64],
        &[0x22; 32],
        "Alice",
        TrustPolicy::Ask,
        1_760_000_000,
        &[],
    )
    .unwrap();
    let (c_bob, _) = pair_contact(
        &issue_certificate(bob.own_keys()),
        &[0x33; 64],
        &[0x44; 32],
        "Bob",
        TrustPolicy::AutoAccept,
        1_760_000_000,
        &["Alice".into()],
    )
    .unwrap();
    let alice_short = c_alice.record().id.short_hex();
    let bob_short = c_bob.record().id.short_hex();
    store.add_contact(c_alice).unwrap();
    store.add_contact(c_bob).unwrap();
    store.save(store_path, &key).unwrap();
    (alice_short, bob_short)
}

#[test]
fn contacts_cli_lifecycle_sanitization_and_l10n() {
    let dir = std::env::temp_dir().join(format!("td-cli-bin-contacts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("contacts.tdc");

    // 1. Empty store prints localized empty notice.
    let out = run_cli(&["contacts", "list"], &store_path, "en_US.UTF-8");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        "No saved contacts."
    );

    // 2. Turkish help renders localized contacts subcommands cleanly.
    let help_tr = run_cli(&["contacts", "--help"], &store_path, "tr_TR.UTF-8");
    assert!(help_tr.status.success());
    let help_text = String::from_utf8(help_tr.stdout).unwrap();
    assert!(help_text.contains("Kayıtlı kişileri yönet."));
    assert!(help_text.contains("Kayıtlı kişileri listele."));

    // 3. Seed encrypted store and exercise list/show/rename/block/delete.
    let (alice_short, bob_short) = seed_store(&store_path);

    let list = run_cli(&["contacts", "list"], &store_path, "en_US.UTF-8");
    assert!(list.status.success());
    let listed = String::from_utf8(list.stdout).unwrap();
    assert!(listed.contains(&alice_short) && listed.contains("Alice"));
    assert!(listed.contains(&bob_short) && listed.contains("Bob"));

    let show = run_cli(
        &["contacts", "show", &alice_short],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(show.status.success());
    let shown = String::from_utf8(show.stdout).unwrap();
    assert!(shown.contains("name:    Alice"));
    assert!(shown.contains("kind:    device"));

    // 4. Control & Bidi chars in missing query are escaped via reveal_controls!
    let evil = run_cli(
        &["contacts", "show", "bad\u{202E}\u{1b}[31mname"],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(!evil.status.success());
    let evil_err = String::from_utf8(evil.stderr).unwrap();
    assert!(evil_err.contains("<U+202E>") && evil_err.contains("<U+001B>"));
    assert!(!evil_err.contains('\u{202E}') && !evil_err.contains('\u{1b}'));

    // 5. Rename rejects homoglyph, invisible/nonchar/separator spoofs, and duplicate "...",
    // and accepts a valid new name.
    let dup = run_cli(
        &["contacts", "rename", "Alice", "B0b"],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(!dup.status.success());
    assert!(
        String::from_utf8(dup.stderr)
            .unwrap()
            .contains("too similar")
    );

    for spoof in [
        "Bob\u{2061}",
        "Bob\u{E0020}",
        "Bob\u{FDD0}",
        "Ali\u{2028}ce",
        "Ali\u{2029}ce",
    ] {
        let rej = run_cli(
            &["contacts", "rename", "Alice", spoof],
            &store_path,
            "en_US.UTF-8",
        );
        assert!(!rej.status.success(), "spoof {spoof:?} must be rejected");
        assert!(
            String::from_utf8(rej.stderr)
                .unwrap()
                .contains("not allowed")
        );
    }

    // Rename Alice to "...", then verify renaming Bob to "..." is rejected as duplicate.
    let dot_a = run_cli(
        &["contacts", "rename", "Alice", "..."],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(dot_a.status.success());
    let dot_b = run_cli(
        &["contacts", "rename", "Bob", "..."],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(!dot_b.status.success());
    assert!(
        String::from_utf8(dot_b.stderr)
            .unwrap()
            .contains("too similar")
    );

    let ren = run_cli(
        &["contacts", "rename", "...", "Alicia"],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(ren.status.success());
    assert!(String::from_utf8(ren.stdout).unwrap().contains("Alicia"));

    // 6. Block Bob and verify send --to rejects blocked contact cleanly.
    let blk = run_cli(&["contacts", "block", "Bob"], &store_path, "en_US.UTF-8");
    assert!(blk.status.success());
    assert!(String::from_utf8(blk.stdout).unwrap().contains("Blocked"));

    let send_blocked = run_cli(
        &["send", "--text", "hi", "--to", &bob_short],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(!send_blocked.status.success());
    assert!(
        String::from_utf8(send_blocked.stderr)
            .unwrap()
            .contains("blocked")
    );

    // 6b. `send --to Alicia` under Turkish locale emits localized cliErrRendezvous
    // and sanitized detail line without leaking petnames or daily inbox slots (D2).
    let send_alicia = run_cli(
        &["send", "--text", "hi", "--to", "Alicia"],
        &store_path,
        "tr_TR.UTF-8",
    );
    assert!(!send_alicia.status.success());
    let send_err = String::from_utf8(send_alicia.stderr).unwrap();
    assert!(!send_err.contains("totaldrop: contact "));
    assert!(!send_err.contains("Alicia"));
    assert!(!send_err.contains("daily inbox "));
    assert!(send_err.contains("contact inbox transport awaits server deployment (#37)"));

    // 7. Delete Alicia and verify store becomes empty.
    let del = run_cli(
        &["contacts", "delete", "Alicia"],
        &store_path,
        "en_US.UTF-8",
    );
    assert!(del.status.success());
    assert!(String::from_utf8(del.stdout).unwrap().contains("Deleted"));

    let list_after = run_cli(&["contacts", "list"], &store_path, "en_US.UTF-8");
    assert!(list_after.status.success());
    assert_eq!(
        String::from_utf8(list_after.stdout).unwrap().trim(),
        "No saved contacts."
    );

    // 8. Key-detached garbage store exits 1 with cliErrStorage and creates NO .key file.
    let garbage_path = dir.join("garbage.tdc");
    let garbage_key = default_key_path_for(&garbage_path);
    std::fs::write(&garbage_path, b"not a valid contact store at all!!!").unwrap();
    let garbage_list = run_cli(&["contacts", "list"], &garbage_path, "en_US.UTF-8");
    assert!(!garbage_list.status.success());
    let garbage_err = String::from_utf8(garbage_list.stderr).unwrap();
    assert!(
        garbage_err.contains("could not be read or saved"),
        "expected cliErrStorage, got: {garbage_err}"
    );
    assert!(
        !garbage_key.exists(),
        "contacts list must not create garbage.tdc.key"
    );

    // 9. Missing store delete/block/rename exits 1 with NotFound and creates NO .key file.
    let missing_path = dir.join("nonexistent.tdc");
    let missing_key = default_key_path_for(&missing_path);
    for args in [
        &["contacts", "delete", "unknown1234"][..],
        &["contacts", "block", "unknown1234"][..],
        &["contacts", "rename", "unknown1234", "NewName"][..],
    ] {
        let res = run_cli(args, &missing_path, "en_US.UTF-8");
        assert!(!res.status.success());
        assert!(
            String::from_utf8(res.stderr)
                .unwrap()
                .contains("No saved contact matches unknown1234.")
        );
        assert!(
            !missing_key.exists(),
            "{args:?} must not create nonexistent.tdc.key"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
