#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Mutation tests for the Tamarin models in formal/.

A proof only means something if the model would fail without the rule it
relies on. Each mutant below breaks one check in a copy of the model and
adds an attack lemma; Tamarin must find the attack trace in the mutant.
The same scenario is a proved lemma in the real model (check.sh). The
model's own lemmas are dropped from the mutant: a [reuse] helper that the
mutation makes false would otherwise be assumed and hide the attack. Every
lemma must therefore come after all rules and restrictions; a [sources]
lemma would be dropped too, which is sound but may keep a mutant search
from ending.

Usage: formal/mutants.py [tamarin-prover command]
"""

import os
import re
import shlex
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
CHAIN = os.path.join(HERE, "hayalet-halka-zincir.spthy")
LOG = os.path.join(HERE, "hayalet-halka-gunluk.spthy")
FRESH = os.path.join(HERE, "hayalet-halka-tazelik.spthy")
SECRET = os.path.join(HERE, "hayalet-halka-gizlilik.spthy")
RECOVERY = os.path.join(HERE, "hayalet-halka-kurtarma.spthy")
STRICT = os.path.join(HERE, "hayalet-halka-sikimod.spthy")
FORK = os.path.join(HERE, "ghost-ring-fork.spthy")
HYBRID = os.path.join(HERE, "hybrid-handshake.spthy")
TIMEOUT = int(os.environ.get("LEMMA_TIMEOUT", "600"))

BOUND_ONE_STEP = """
    & (All t #x #y. Step(t) @ x & Step(t) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AT') @ x)
    & not (Ex #x. Step('MR') @ x) & not (Ex #x. Step('AR') @ x)
    & not (Ex #x. Step('MA') @ x)"
"""

# Part 2: once a member removed n from h1, a reader still accepts a rotate
# signed by n on h1. n's IK leaks; the honest remove is in the log.
LOCKOUT_ATTACK = """
lemma attack:
  exists-trace
  "Ex c r h0 h1 n d nr #p #i #t #j.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, d) @ i
    & h1 = h(<'rec', r, h0, 'add', n, d>)
    & Signed(d, r, h1, 'remove', h(n)) @ t
    & Accept(c, r, h1, 'rotate', nr, n) @ j
    & #t < #j
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AR') @ x)"
"""

# Part 3: the rotate-branch attack of part 2. A contact follows a rotate by
# n, a member then removes n from that head, and n extends the contact's
# branch after the removal.
ROTATE_BRANCH_ATTACK = """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r h0 h1 h2 n d nr nr2 #p #i #k #t #j.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, d) @ i
    & h1 = h(<'rec', r, h0, 'add', n, d>)
    & Accept(c, r, h1, 'rotate', nr, n) @ k
    & h2 = h(<'rec', r, h1, 'rotate', nr, n>)
    & Signed(d, r, h1, 'remove', h(n)) @ t
    & Accept(c, r, h2, 'rotate', nr2, n) @ j
    & #k < #t & #t < #j
    & (All u #x #y. Step(u) @ x & Step(u) @ y & not (u = 'AT') ==> #x = #y)
    & (All #x. Step('AT') @ x ==> #x = #k | #x = #j)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AR') @ x)
    & not (Ex e #x. RevA1(e) @ x) & not (Ex e #x. RevA2(e) @ x)
    & (All e #x. RevIK(e) @ x ==> e = n)
    & (All c2 r2 h #x. Pin(c2, r2, h) @ x ==> #x = #p)
    & (All L v #x #y. Old(L, v) @ x & Old(L, v) @ y ==> #x = #y)"
"""

# Part 3, smaller: a contact follows n's rotate on the head from which a
# member removes n (the negation of no_rotate_branch_past_removal).
ROTATE_AND_REMOVE_ATTACK = """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r h0 h1 n d nr #p #i #k #t.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, d) @ i
    & h1 = h(<'rec', r, h0, 'add', n, d>)
    & Accept(c, r, h1, 'rotate', nr, n) @ k
    & Signed(d, r, h1, 'remove', h(n)) @ t
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AR') @ x)
    & not (Ex e #x. RevA1(e) @ x) & not (Ex e #x. RevA2(e) @ x)
    & (All e #x. RevIK(e) @ x ==> e = n)
    & (All c2 r2 h #x. Pin(c2, r2, h) @ x ==> #x = #p)
    & (All L v #x #y. Old(L, v) @ x & Old(L, v) @ y ==> #x = #y)"
"""

# Rules a mutant's attack does not need, dropped so that the search ends.
# Dropping rules only removes traces, so an attack found in the smaller
# model is an attack on the mutant too. A rule ends at the first blank
# line or the next rule, so rules must not contain blank lines.
SECRET_UNUSED = [
    "Log_Write_AK_1", "Log_Write_AK_2", "Log_Write_IK_1", "Log_Write_IK_2",
    "Reveal_IK", "Reveal_A1", "Reveal_A2", "Reveal_State", "Reveal_Ring_1",
    "Reveal_Ring_2", "Accept_Rotate_1", "Accept_Rotate_2", "Accept_Remove_1",
    "Accept_Remove_2", "Log_Age", "Member_Add_2", "Member_Remove_2",
]

RECOVERY_UNUSED = [
    "Device_Join_Request", "Member_Add_1", "Member_Add_2", "Member_Remove_1",
    "Member_Remove_2", "Member_Rotate_1", "Member_Rotate_2", "Accept_Add_1",
    "Accept_Add_2", "Accept_Remove_1", "Accept_Remove_2", "Accept_Rotate_1",
    "Accept_Rotate_2", "Log_Write_AK_1", "Log_Write_AK_2", "Log_Write_IK_1",
    "Log_Write_IK_2", "Reveal_IK", "Reveal_A1", "Reveal_A2", "Owner_Recover_2",
    "Log_Write_RK_2", "Device_Accept_Recover_2", "Contact_Accept_Recover_2",
    "Member_Reject_2",
]

# Part 4b: rules a mutant's attack does not need, dropped so that its
# search ends (sound for an exists-trace attack: fewer rules, fewer traces).
STRICT_RECOVERY = [
    "Owner_Recover_1", "Owner_Recover_2", "Log_Write_RK_1", "Log_Write_RK_2",
    "Device_Accept_Recover_1", "Device_Accept_Recover_2",
    "Contact_Accept_Recover_1", "Contact_Accept_Recover_2",
]
STRICT_RK_REMOVE = [
    "Owner_RK_Remove_1", "Owner_RK_Remove_2", "Log_Write_RKR",
    "Accept_RK_Remove_1", "Accept_RK_Remove_2",
]
STRICT_ADD = [
    "Device_Join_Request", "Propose_Add_1", "Propose_Add_2",
    "Accept_Prop_Add_1", "Accept_Prop_Add_2",
]
STRICT_PROPOSE_AND_REJECT = [
    "Propose_Remove_1", "Propose_Remove_2", "Log_Write_Prop_1",
    "Log_Write_Prop_2", "Accept_Prop_Remove_1", "Accept_Prop_Remove_2",
    "Member_Reject_1", "Member_Reject_2", "Log_Write_Reject_1",
    "Log_Write_Reject_2",
]

# Part 4b, strict_immediate_accept: the reader follows a single-signature
# remove from the head's log at once, as in the default mode.
IMMEDIATE_REMOVE = r"""rule Accept_Immediate_Remove_1:
    let s = <sik, sa1, sa2>
        body = <'prop', r, m, 'remove', h(x), s>
    in
    [ View(o, r, m, s, x), In(<body, sig1, sig2>) ]
  --[ Eq(verify(sig1, <'ed', body>, sa1), true), Eq(verify(sig2, <'ml', body>, sa2), true),
      NotEmpty(x), ReadChange(r, m, body, 'none'), Accept(o, r, m, 'premove', h(x), s) ]->
    [ View(o, r, h(body), s, 'empty'), !Head(r, h(body), s, 'empty') ]
"""


# Part 4c: unused rule groups dropped per mutant to keep attack searches fast.
FORK_POLICY = [
    "Member_Policy_Strict", "Member_Policy_Default", "Member_Remove_Strict_1",
    "Contact_Accept_Remove_Strict_1", "Contact_Accept_Policy_Strict",
    "Contact_Accept_Policy_Default",
]
FORK_PHRASE = [
    "Member_Change_Phrase_Default", "Device_Activate_Change_Phrase_Default",
    "Member_Change_Phrase_Strict", "Device_Activate_Change_Phrase_Strict",
    "Contact_Accept_Change_Phrase_Default",
    "Contact_Accept_Change_Phrase_Strict",
]
FORK_RECOVERY = [
    "Member_Recovery_Reject", "Log_Write_Recovery", "Log_Age_Rec",
    "Owner_Recover", "Contact_Accept_Recovery_Reject",
    "Contact_Accept_Recovery",
]
FORK_CONTACTS_RESOLVE = [
    "Contact_Accept_Resolve_Fork_1", "Contact_Accept_Resolve_Fork_2",
    "Contact_Accept_Resolve_Fork_Override",
]


MUTANTS = [
    {
        "name": "accept_checks_ed_half_only",
        "why": "a contact checks only the Ed25519 half of the AK signature",
        "model": CHAIN,
        "edits": [
            ("rule Accept_Add_1:",
             r"(rule Accept_Add_1:(?:(?!\nrule ).)*?)      Eq\(verify\(sig2, <'ml', body>, sa2\), true\),\n",
             r"\1", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 n s #p #i #k.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, s) @ i
    & RevA1(s) @ k
    & not (Ex #x. RevA2(s) @ x)
    & not (Ex #j. Signed(s, r, h0, 'add', n) @ j)""" + BOUND_ONE_STEP,
    },
    {
        "name": "add_does_not_bind_previous_head",
        "why": "an add record does not name the head it extends; an old add replays",
        "model": CHAIN,
        "edits": [
            ("honest add", r"body = <'rec', h\(rb\), h\(hb\), 'add', n, d>",
             "body = <'rec', h(rb), 'any', 'add', n, d>", 2),
            ("accepted add", r"body = <'rec', r, hh, 'add', n, s>",
             "body = <'rec', r, 'any', 'add', n, s>", 2),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 h1 h2 n s #p #i #j #k.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, s) @ i
    & h1 = h(<'rec', r, 'any', 'add', n, s>)
    & Accept(c, r, h1, 'remove', h(n), s) @ j
    & Accept(c, r, h2, 'add', n, s) @ k
    & not (Ex #x. Signed(s, r, h2, 'add', n) @ x)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AT') @ x)
    & (All #x #y. Step('MA') @ x & Step('MA') @ y ==> #x = #y)
    & (All #x #y. Step('MR') @ x & Step('MR') @ y ==> #x = #y)
    & (All #x #y. Step('AR') @ x & Step('AR') @ y ==> #x = #y)"
""",
    },
    {
        "name": "rotate_signature_not_checked",
        "why": "a contact accepts a rotate without checking its IK signature",
        "model": CHAIN,
        "edits": [
            ("rule Accept_Rotate_1:",
             r"(rule Accept_Rotate_1:(?:(?!\nrule ).)*?)  --\[ (Step\('AT'\), )Eq\(verify\(sig, <'ik', body>, sik\), true\),\n      ",
             r"\1  --[ \2", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 x s #p #i.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'rotate', x, s) @ i
    & not (Ex d #k. RevIK(d) @ k)
    & not (Ex #j. Signed(s, r, h0, 'rotate', x) @ j)
    & (All t #x #y. Step(t) @ x & Step(t) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('MA') @ x)
    & not (Ex #x. Step('AA') @ x) & not (Ex #x. Step('AR') @ x)
    & not (Ex #x. Step('MR') @ x)"
""",
    },
    {
        "name": "accept_checks_ml_half_only",
        "why": "a contact checks only the ML-DSA half of the AK signature",
        "model": CHAIN,
        "edits": [
            ("rule Accept_Add_1:",
             r"(rule Accept_Add_1:(?:(?!\nrule ).)*?)Eq\(verify\(sig1, <'ed', body>, sa1\), true\),\n      ",
             r"\1", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 n s #p #i #k.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, s) @ i
    & RevA2(s) @ k
    & not (Ex #x. RevA1(s) @ x)
    & not (Ex #j. Signed(s, r, h0, 'add', n) @ j)""" + BOUND_ONE_STEP,
    },
    {
        "name": "accept_signer_not_member",
        "why": "a contact takes the signer's keys from the record, not from its view",
        "model": CHAIN,
        "edits": [
            ("premise", r"(rule Accept_Add_1:(?:(?!\nrule ).)*?)\[ View\(o, r, hh, s, 'empty'\)",
             r"\1[ View(o, r, hh, m, 'empty')", 1),
            ("conclusion", r"(rule Accept_Add_1:(?:(?!\nrule ).)*?)\[ View\(o, r, h\(body\), s, n\) \]",
             r"\1[ View(o, r, h(body), m, n) ]", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 n s #p #i.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, s) @ i
    & not (Ex #x. DeviceNew(s) @ x)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)""" + BOUND_ONE_STEP,
    },
    {
        "name": "remove_signature_not_checked",
        "why": "a contact accepts a remove without checking its AK signature",
        "model": CHAIN,
        "edits": [
            ("rule Accept_Remove_1:",
             r"(rule Accept_Remove_1:(?:(?!\nrule ).)*?)Eq\(verify\(sig1, <'ed', body>, sa1\), true\),\n      Eq\(verify\(sig2, <'ml', body>, sa2\), true\),\n      ",
             r"\1", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 h1 n s #p #i #j.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, s) @ i
    & h1 = h(<'rec', r, h0, 'add', n, s>)
    & Accept(c, r, h1, 'remove', h(n), s) @ j
    & not (Ex #x. Signed(s, r, h1, 'remove', h(n)) @ x)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)
    & (All t #x #y. Step(t) @ x & Step(t) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AT') @ x)
    & not (Ex #x. Step('MR') @ x)"
""",
    },
    {
        "name": "honest_remove_not_logged",
        "why": "witnesses do not enforce inclusion: the server censors an honest remove",
        "model": LOG,
        "edits": [
            ("remove LogValid",
             r"(rule Member_Remove_[12]:(?:(?!\nrule ).)*?)LogValid\(h\(<'log', h\(hb\)>\), body, 'ak'\), ",
             r"\1", 2),
            ("remove LogEntry",
             r"(rule Member_Remove_[12]:(?:(?!\nrule ).)*?),\n      !LogEntry\([^\n]*\) \]",
             r"\1 ]", 2),
        ],
        "lemma": LOCKOUT_ATTACK,
    },
    {
        "name": "reader_accepts_rotate_despite_fork",
        "why": "a reader lets a rotate win over an AK record under the same head (fork rule 1)",
        "model": LOG,
        "edits": [
            ("Log_Read_IK looks at rotates only",
             r"(restriction Log_Read_IK:\n  \"All L v v2) k( #i #t\.[^\"]*)LogValid\(L, v2, k\)",
             r"\1\2LogValid(L, v2, 'ik')", 1),
        ],
        "lemma": LOCKOUT_ATTACK,
    },
    {
        "name": "reader_ignores_ak_fork",
        "why": "a reader does not look for a second AK record under the same head",
        "model": LOG,
        "edits": [
            ("restriction Log_Read_AK",
             r"restriction Log_Read_AK:\n  \"[^\"]*\"\n", "", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c1 c2 r h0 n1 n2 s #p #q #i #j.
      Pin(c1, r, h0) @ p & Pin(c2, r, h0) @ q
    & Accept(c1, r, h0, 'add', n1, s) @ i
    & Accept(c2, r, h0, 'add', n2, s) @ j
    & not (n1 = n2)
    & (All t #x #y. Step(t) @ x & Step(t) @ y & not (t = 'AA') ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AT') @ x)
    & not (Ex #x. Step('MR') @ x) & not (Ex #x. Step('AR') @ x)"
""",
    },
    {
        "name": "accept_from_network_not_log",
        "why": "a contact takes an add record from the network instead of the log",
        "model": LOG,
        "edits": [
            ("rule Accept_Add_1:",
             r"(rule Accept_Add_1:(?:(?!\nrule ).)*?)!LogEntry\(h\(<'log', hh>\), <body, sig1, sig2>\)",
             r"\1In(<body, sig1, sig2>)", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r h0 n s #p #i.
      Pin(c, r, h0) @ p
    & Accept(c, r, h0, 'add', n, s) @ i
    & not (Ex k #t. LogValid(h(<'log', h0>), <'rec', r, h0, 'add', n, s>, k) @ t)""" + BOUND_ONE_STEP,
    },
    {
        "name": "rotate_followed_before_settled",
        "why": "a reader follows a rotate as soon as it is logged (part 2's rule)",
        "model": FRESH,
        "edits": [
            ("restriction Rotate_Settled",
             r"restriction Rotate_Settled:\n  \"[^\"]*\"\n", "", 1),
        ],
        "lemma": ROTATE_BRANCH_ATTACK,
    },
    {
        "name": "writer_not_fresh",
        "why": "an honest device writes from a head under which a rotate has settled",
        "model": FRESH,
        "edits": [
            ("restriction Writer_Fresh",
             r"restriction Writer_Fresh:\n  \"[^\"]*\"\n", "", 1),
        ],
        "lemma": ROTATE_AND_REMOVE_ATTACK,
    },
    {
        "name": "contact_sends_without_freshness",
        "why": "a contact sends without checking the log under its head",
        "model": SECRET,
        "edits": [
            ("restriction Contact_Fresh_Send",
             r"restriction Contact_Fresh_Send:\n(?:  [^\n]*\n)+?(?=\n)", "", 1),
        ],
        "drop": SECRET_UNUSED + ["Member_Rotate_1", "Member_Rotate_2", "Device_Offer_1",
                                 "Device_Offer_2", "Contact_Receive_1", "Contact_Receive_2"],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r hh f a b d x #t #i.
      Signed(d, r, hh, 'remove', h(x)) @ t
    & SentOffer(c, r, hh, f, a, b) @ i
    & #t < #i
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AT') @ x)
    & not (Ex #x. Step('AR') @ x)
    & not (Ex y z #x. ExtWrite(y, z) @ x)"
""",
    },
    {
        "name": "receive_without_freshness",
        "why": "a contact takes an offer without checking the log under the sender's head",
        "model": SECRET,
        "edits": [
            ("restriction Contact_Fresh_Receive",
             r"restriction Contact_Fresh_Receive:\n(?:  [^\n]*\n)+?(?=\n)", "", 1),
        ],
        "drop": SECRET_UNUSED + ["Member_Rotate_1", "Member_Rotate_2", "Contact_Send",
                                 "Contact_Send_Offer", "Device_Offer_1", "Contact_Receive_1"],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r hh g d x #t #i.
      Signed(d, r, hh, 'remove', h(x)) @ t
    & Received(c, r, hh, g, x) @ i
    & #t < #i
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & not (Ex #x. Step('MT') @ x) & not (Ex #x. Step('AT') @ x)
    & not (Ex #x. Step('AR') @ x)
    & not (Ex y z #x. ExtWrite(y, z) @ x)"
""",
    },
    {
        "name": "rotator_follows_own_rotate_at_once",
        "why": "a device moves to the head of its own rotate before it settles",
        "model": SECRET,
        "edits": [
            ("Member_Rotate_1 view",
             r"\[ View\(d, h\(rb\), h\(hb\), d, y\), Out\(<body, sign\(<'ik'",
             "[ View(d, h(rb), h(body), d, y), Out(<body, sign(<'ik'", 1),
            ("Member_Rotate_2 view",
             r"\[ View\(d, h\(rb\), h\(hb\), y, d\), Out\(<body, sign\(<'ik'",
             "[ View(d, h(rb), h(body), y, d), Out(<body, sign(<'ik'", 1),
        ],
        "drop": SECRET_UNUSED + ["Member_Rotate_2", "Device_Offer_1", "Device_Offer_2",
                                 "Contact_Receive_1", "Contact_Receive_2"],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex r h1 nr s k d x #t #i.
      Signed(d, r, h(<'rec', r, h1, 'rotate', nr, s, k>), 'remove', h(x)) @ t
    & Fresh(h(<'log', h1>)) @ i
    & #t < #i
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & not (Ex #x. Step('AT') @ x) & not (Ex #x. Step('AR') @ x)
    & not (Ex y z #x. ExtWrite(y, z) @ x)"
""",
    },
    {
        "name": "send_offer_no_recheck",
        "why": "a contact checks freshness only when it looks up the head's key, not when it sends",
        "model": SECRET,
        "edits": [
            ("Contact_Send_Offer recheck",
             r"--\[ Fresh\(h\(<'log', hh>\)\), FreshSend\(h\(<'log', hh>\)\), SentOffer",
             "--[ SentOffer", 1),
        ],
        "drop": SECRET_UNUSED + ["Member_Rotate_1", "Member_Rotate_2", "Device_Offer_1",
                                 "Device_Offer_2", "Contact_Receive_1", "Contact_Receive_2"],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r hh f a b d x #t #i.
      Signed(d, r, hh, 'remove', h(x)) @ t
    & SentOffer(c, r, hh, f, a, b) @ i
    & #t < #i
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "receive_signature_not_checked",
        "why": "a contact takes an offer as the ring's without checking its IK signature",
        "model": SECRET,
        "edits": [
            ("rule Contact_Receive_1:",
             r"(rule Contact_Receive_1:(?:(?!\nrule ).)*?)Eq\(verify\(sig, <'offer', r, hh, g>, sik\), true\),\n      ",
             r"\1", 1),
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r hh g s #p #i.
      Pin(c, r, hh) @ p
    & Received(c, r, hh, g, s) @ i
    & not (Ex a b e f #o. OfferedBy(a, b, e, f) @ o)
    & not (Ex e #x. RevIK(e) @ x)
    & not (Ex u #x. Step(u) @ x)
    & not (Ex y z #x. ExtWrite(y, z) @ x)"
""",
    },
    {
        "name": "recovery_without_wait",
        "why": "a device follows a recovery before it has settled",
        "model": RECOVERY,
        "edits": [
            ("Device_Accept_Recover_1 wait",
             r"(rule Device_Accept_Recover_1:(?:(?!\nrule ).)*?)Settled\(h\(<'rlog', m>\), <body, sig>\), ",
             r"\1", 1),
        ],
        "drop": RECOVERY_UNUSED,
        "lemma": """
lemma attack:
  exists-trace
  "Ex o r m n #k.
      Accept(o, r, m, 'recover', n, 'rk') @ k
    & not (Ex v #x. Old(h(<'rlog', m>), v) @ x & #x < #k)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "recovery_beats_ak_record",
        "why": "a reader follows a recovery although a member wrote an AK record from the same membership period",
        "model": RECOVERY,
        "edits": [
            ("restriction Rec_Priority",
             r"restriction Rec_Priority:\n(?:  [^\n]*\n)+?(?=\n)", "", 1),
        ],
        "drop": RECOVERY_UNUSED,
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex d r m o n #t #k.
      HonestAK(d, r, m) @ t
    & Accept(o, r, m, 'recover', n, 'rk') @ k
    & #t < #k
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "contact_skips_words",
        "why": "a contact follows a recovery without comparing the words again",
        "model": RECOVERY,
        "edits": [
            ("Contact_Accept_Recover_1 words",
             r"(rule Contact_Accept_Recover_1:(?:(?!\nrule ).)*?)!Words\(r, h\(body\)\), ",
             r"\1", 1),
        ],
        "drop": RECOVERY_UNUSED,
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r m n #k.
      ContactRecovered(c, r, m, n) @ k
    & not (Ex #o. OwnerRecovered(r, m, n) @ o)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "recoveries_not_a_fork",
        "why": "readers follow one of two recoveries against the same period without stopping",
        "model": RECOVERY,
        "edits": [
            ("restriction Rec_Single",
             r"restriction Rec_Single:\n(?:  [^\n]*\n)+?(?=\n)", "", 1),
        ],
        "drop": RECOVERY_UNUSED,
        "lemma": """
lemma attack:
  exists-trace
  "Ex r m v v2 #i #j.
      ReadRec(r, m, v) @ i
    & ReadRec(r, m, v2) @ j
    & not (v = v2)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "strict_immediate_accept",
        "why": "a reader of a strict ring follows a single-signature remove at once",
        "model": STRICT,
        "edits": [
            ("immediate accept", r"//STRICT_IMMEDIATE_ACCEPT\n", IMMEDIATE_REMOVE.replace("\\", "\\\\"), 1),
        ],
        "drop": STRICT_RECOVERY + STRICT_RK_REMOVE + STRICT_ADD,
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r m d e #p #q #k.
      Pin(c, r, m) @ p
    & Created(r, d, e) @ q
    & ReadChange(r, m, <'prop', r, m, 'remove', h(e), d>, 'none') @ k
    & Accept(c, r, m, 'premove', h(e), d) @ k
    & not (Ex L v #t. Old(L, v) @ t & #t < #k)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All c2 r2 m2 #y. Pin(c2, r2, m2) @ y ==> #y = #p)"
""",
    },
    {
        "name": "proposal_without_wait",
        "why": "a reader follows a pending remove before it has settled",
        "model": STRICT,
        "edits": [
            ("Accept_Prop_Remove_1 wait",
             r"(rule Accept_Prop_Remove_1:(?:(?!\nrule ).)*?)Settled\(h\(<'prop', m>\), <body, sig1, sig2>\), ",
             r"\1", 1),
        ],
        "drop": STRICT_RECOVERY + STRICT_RK_REMOVE + STRICT_ADD,
        "lemma": """
lemma attack:
  exists-trace
  "Ex r m v x #k.
      ReadChange(r, m, v, x) @ k
    & not (Ex L s #t. Old(L, <v, s>) @ t & #t < #k)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "veto_ignored",
        "why": "a reader follows a proposal although a member rejected it in time",
        "model": STRICT,
        "edits": [
            ("restriction Not_Rejected",
             r"restriction Not_Rejected:\n(?:  [^\n]*\n)+?(?=\n)", "", 1),
        ],
        "drop": STRICT_RECOVERY + STRICT_RK_REMOVE + STRICT_ADD,
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r m d e #p #q #v #t #k.
      Pin(c, r, m) @ p
    & Created(r, d, e) @ q
    & HonestProp(d, r, m, <'prop', r, m, 'remove', h(e), d>) @ v
    & HonestReject(e, r, m, <'prop', r, m, 'remove', h(e), d>) @ t
    & ReadChange(r, m, <'prop', r, m, 'remove', h(e), d>, 'none') @ k
    & not (Ex L s #o. Old(L, <<'prop', r, m, 'remove', h(e), d>, s>) @ o & #o < #t)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All c2 r2 m2 #y. Pin(c2, r2, m2) @ y ==> #y = #p)
    & (All r2 m2 v2 x2 #y. Logged(r2, m2, v2, x2) @ y ==> #y = #v)"
""",
    },
    {
        "name": "rk_remove_by_phrase_alone",
        "why": "rk_remove needs only RK, so the phrase alone removes an honest device",
        "model": STRICT,
        "edits": [
            ("Log_Write_RKR staying member's AK",
             r"(rule Log_Write_RKR:(?:(?!\nrule ).)*?)Eq\(verify\(sig1, <'ed', body>, ba1\), true\), Eq\(verify\(sig2, <'ml', body>, ba2\), true\),\n      ",
             r"\1", 1),
            ("Accept_RK_Remove_1 staying member's AK",
             r"(rule Accept_RK_Remove_1:(?:(?!\nrule ).)*?)Eq\(verify\(sig1, <'ed', body>, ba1\), true\), Eq\(verify\(sig2, <'ml', body>, ba2\), true\),\n      ",
             r"\1", 1),
        ],
        "drop": STRICT_RECOVERY + STRICT_ADD + STRICT_PROPOSE_AND_REJECT,
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r m d e #p #q #k.
      Pin(c, r, m) @ p
    & Created(r, d, e) @ q
    & Accept(c, r, m, 'rkremove', h(d), e) @ k
    & not (Ex #w. OwnerRKRemoved(r, m, d) @ w)
    & not (Ex y #y. RevA1(y) @ y) & not (Ex y #y. RevA2(y) @ y)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All c2 r2 m2 #y. Pin(c2, r2, m2) @ y ==> #y = #p)"
""",
    },
    {
        "name": "exemption_only_in_veto",
        "why": "Change_Single counts x's own reject of rk_remove(x) while Not_Rejected exempts it, so readers split",
        "model": STRICT,
        "edits": [
            ("Change_Single exemption",
             r"(restriction Change_Single:(?:(?!\nrestriction ).)*?) & not \(h\(w\) = x2\)",
             r"\1", 1),
        ],
        "drop": STRICT_RECOVERY + STRICT_ADD + [
            "Member_Reject_1", "Member_Reject_2", "Log_Write_Prop_1",
            "Log_Write_Prop_2", "Log_Write_RKR",
        ],
        "lemma": """
lemma attack:
  exists-trace
  "Ex c r m d e o L sg #p #q #ow #w #a #v #i #j.
      Pin(c, r, m) @ p
    & Created(r, d, e) @ q
    & OwnerRKRemoved(r, m, e) @ ow
    & Rejects(r, m, h(<'rkprop', r, m, 'rkremove', h(e), d>), e) @ w
    & Old(L, <<'rkprop', r, m, 'rkremove', h(e), d>, sg>) @ a
    & HonestProp(d, r, m, <'prop', r, m, 'remove', h(e), d>) @ v
    & #ow < #w & #w < #a & #a < #v
    & Accept(o, r, m, 'premove', h(e), d) @ i
    & Accept(c, r, m, 'rkremove', h(e), d) @ j
    & not (Ex r2 #y. RevPhrase(r2) @ y)
    & not (Ex #y. RevA1(d) @ y) & not (Ex #y. RevA2(d) @ y)
    & (All c2 r2 m2 #y. Pin(c2, r2, m2) @ y ==> #y = #p)
    & (All r2 m2 v2 x2 #y. Logged(r2, m2, v2, x2) @ y ==> #y = #ow | #y = #v)
    & (All r2 m2 hv w3 #y. Rejects(r2, m2, hv, w3) @ y ==> #y = #w)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)"
""",
    },
    {
        "name": "changes_not_a_fork",
        "why": "two readers follow different changes from the same period",
        "model": STRICT,
        "edits": [
            ("restriction Change_Single",
             r"restriction Change_Single:\n(?:  [^\n]*\n)+?(?=\n)", "", 1),
        ],
        "drop": STRICT_RECOVERY + STRICT_ADD,
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r m d e #p #q #v1 #v2 #i #j.
      Pin(c, r, m) @ p
    & Created(r, d, e) @ q
    & HonestProp(d, r, m, <'prop', r, m, 'remove', h(e), d>) @ v1
    & HonestProp(e, r, m, <'prop', r, m, 'remove', h(d), e>) @ v2
    & ReadChange(r, m, <'prop', r, m, 'remove', h(e), d>, 'none') @ i
    & ReadChange(r, m, <'prop', r, m, 'remove', h(d), e>, 'none') @ j
    & not (Ex y #y. RevA1(y) @ y) & not (Ex y #y. RevA2(y) @ y)
    & not (Ex r2 m2 hv w #y. Rejects(r2, m2, hv, w) @ y)
    & (All c2 r2 m2 #y. Pin(c2, r2, m2) @ y ==> #y = #p)
    & (All r2 m2 v2 x2 #y. Logged(r2, m2, v2, x2) @ y ==> #y = #v1 | #y = #v2)
    & (All r2 m2 v2 x2 #y. ReadChange(r2, m2, v2, x2) @ y ==> #y = #i | #y = #j)"
""",
    },
    {
        "name": "resolve_without_reverify",
        "why": "a contact accepts resolve_fork without out-of-band re-verification",
        "model": FORK,
        "edits": [
            ("Contact_Accept_Resolve_Fork_1 reverify",
             r"(rule Contact_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?),\n      !Reverify\(r, h\(rf_body\)\) \]",
             r"\1 ]", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_RECOVERY + [
            "Member_Remove_Default_2", "Log_Write_AK2", "Log_Age_AK",
            "Log_Age_AK2", "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Resolve_Fork_2",
            "Contact_Accept_Resolve_Fork_Override",
            "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic=S]:
  exists-trace
  "Ex c r h0 d1 d2 d3 chosen rkp #q #p #k.
      Created(r, d1, d2, d3) @ q
    & GenesisHead(r, h0, rkp) @ q
    & Pin(c, r, h0) @ p
    & ContactResolved(c, r, h0, chosen, rkp) @ k
    & not (Ex #o. OwnerResolved(r, h0, chosen, rkp) @ o)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c2 r2 hh2 #y. Pin(c2, r2, hh2) @ y ==> #y = #p)
    & not (Ex #x. Step('ORF') @ x)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)"
""",
    },
    {
        "name": "device_resolve_without_owner_confirm",
        "why": "an honest remaining ring device accepts resolve_fork without local owner confirmation",
        "model": FORK,
        "edits": [
            ("Device_Accept_Resolve_Fork_1 owner confirm",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?),\n      !OwnerConfirm\(r, h\(rf_body\)\) \]",
             r"\1 ]", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_RECOVERY + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_2", "Log_Write_AK2", "Log_Age_AK",
            "Log_Age_AK2", "Contact_Pin", "Contact_Stay_01", "Contact_Stay_12",
            "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
        ],
        "lemma": """
lemma attack [heuristic=S]:
  exists-trace
  "Ex r h0 d1 d2 d3 chosen rkp #q #k.
      Created(r, d1, d2, d3) @ q
    & GenesisHead(r, h0, rkp) @ q
    & DeviceResolved(d3, r, h0, chosen, rkp) @ k
    & not (Ex #o. OwnerResolved(r, h0, chosen, rkp) @ o)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & not (Ex #x. Step('ORF') @ x)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)"
""",
    },
    {
        "name": "old_rk_accepted_after_change_phrase",
        "why": "a reader checks resolve_fork against the genesis RK instead of the head's current RK",
        "model": FORK,
        "edits": [
            ("Device_Accept_Resolve_Fork_1 genesis RK premise",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?)\[ !Head\(r, hh, pol, rkp, m1, m2, m3\), ",
             r"\1[ !Head(r, hh, pol, rkp, m1, m2, m3), !GenesisRK(r, rkp0), ", 1),
            ("Device_Accept_Resolve_Fork_1 body uses rkp0",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?)rf_body = <'resolve', r, hh, h\(chosen\), rkp>",
             r"\1rf_body = <'resolve', r, hh, h(chosen), rkp0>", 1),
            ("Device_Accept_Resolve_Fork_1 verify uses rkp0",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?)Eq\(verify\(sigr, <'rf', rf_body>, rkp\), true\)",
             r"\1Eq(verify(sigr, <'rf', rf_body>, rkp0), true)", 1),
            ("Device_Accept_Resolve_Fork_1 actions use rkp0",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?)"
             r"ReadResolve\(r, hh, rkp, rf_body\),\n"
             r"      AcceptResolveBranch\(m3, r, hh, chosen, m1, rkp\),\n"
             r"      DeviceResolved\(m3, r, hh, chosen, rkp\),\n"
             r"      ResolvedAt\(m3, r, hh, chosen, rkp\),",
             r"\1ReadResolve(r, hh, rkp0, rf_body),\n"
             r"      AcceptResolveBranch(m3, r, hh, chosen, m1, rkp0),\n"
             r"      DeviceResolved(m3, r, hh, chosen, rkp0),\n"
             r"      ResolvedAt(m3, r, hh, chosen, rkp0),", 1),
        ],
        "drop": FORK_POLICY + FORK_RECOVERY + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_2", "Member_Change_Phrase_Strict",
            "Device_Activate_Change_Phrase_Strict", "Log_Write_AK",
            "Log_Write_AK2", "Log_Write_Resolve", "Log_Age_AK2",
            "Contact_Pin", "Contact_Stay_01", "Contact_Stay_12",
            "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Change_Phrase_Default",
            "Contact_Accept_Change_Phrase_Strict",
        ],
        "lemma": """
lemma attack [heuristic=S]:
  exists-trace
  "Ex o1 o2 r h1 rkp_old rkp_new chosen d1 d2 d3 #q #p #np #k.
      Created(r, d1, d2, d3) @ q
    & PhraseChanged(o1, r, h1, rkp_old, rkp_new) @ p
    & NewPhraseKey(r, rkp_new) @ np
    & ResolvedAt(o2, r, h1, chosen, rkp_old) @ k
    & not (Ex #rev. RevPhrase(rkp_new) @ rev)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)"
""",
    },
    {
        "name": "late_fork_overwrites_head",
        "why": "a reader ignores a conflicting AK record logged earlier under the same head",
        "model": FORK,
        "edits": [
            ("restriction Log_Read_AK",
             r"restriction Log_Read_AK:\n  \"[^\"]*\"\n", "", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_RECOVERY + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_2", "Log_Write_AK2", "Log_Write_Resolve",
            "Log_Age_AK", "Log_Age_AK2", "Log_Age_Rf", "Owner_Resolve_Fork",
            "Contact_Stay_12", "Contact_Accept_Remove_Default_1",
            "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex d1 d2 d3 c r h0 #q #p #t #i.
      Created(r, d1, d2, d3) @ q
    & Pin(c, r, h0) @ p
    & SignedRemove(d1, r, h0, h(d2)) @ t
    & AcceptNormal(c, r, h0, 'remove', h(d1), d2) @ i
    & #t < #i
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c2 r2 hh2 #y. Pin(c2, r2, hh2) @ y ==> #y = #p)
    & not (Ex k #x. RevPhrase(k) @ x)"
""",
    },
    {
        "name": "fork_allows_two_resolutions",
        "why": "readers accept two competing resolve_fork records for the same forked head",
        "model": FORK,
        "edits": [
            ("restriction Resolve_Single",
             r"restriction Resolve_Single:\n  \"[^\"]*\"\n", "", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_RECOVERY + [
            "Log_Write_AK", "Log_Write_AK2", "Log_Write_Resolve",
            "Log_Age_AK", "Log_Age_AK2",
            "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Resolve_Fork_Override",
            "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic={sanity_cp}]:
  exists-trace
  "Ex c1 c2 r h0 rkp v1 v2 d1 d2 d3 #q #p1 #p2 #t1 #t2 #i #j.
      Created(r, d1, d2, d3) @ q
    & GenesisHead(r, h0, rkp) @ q
    & Pin(c1, r, h0) @ p1 & Pin(c2, r, h0) @ p2
    & SignedRemove(d1, r, h0, h(d2)) @ t1
    & SignedRemove(d2, r, h0, h(d1)) @ t2
    & v1 = <'resolve', r, h0, h(<'rec', r, h0, 'remove', h(d2), d1>), rkp>
    & v2 = <'resolve', r, h0, h(<'rec', r, h0, 'remove', h(d1), d2>), rkp>
    & ContactResolved(c1, r, h0, <'rec', r, h0, 'remove', h(d2), d1>, rkp) @ i
    & ContactResolved(c2, r, h0, <'rec', r, h0, 'remove', h(d1), d2>, rkp) @ j
    & ReadResolve(r, h0, rkp, v1) @ i
    & ReadResolve(r, h0, rkp, v2) @ j
    & not (v1 = v2)
    & (All u #x #y. Step(u) @ x & Step(u) @ y & not (u = 'ORF') ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c r2 hh2 #y. Pin(c, r2, hh2) @ y ==> #y = #p1 | #y = #p2)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)
    & not (Ex k #x. RevPhrase(k) @ x)"
""",
    },
    {
        "name": "competing_recovery_splits_contacts",
        "why": "two contacts accept different recovery_add records for the same head and RK",
        "model": FORK,
        "edits": [
            ("restriction Rec_Single",
             r"restriction Rec_Single:\n  \"[^\"]*\"\n", "", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_2", "Member_Recovery_Reject",
            "Log_Write_AK", "Log_Write_AK2", "Log_Write_Resolve",
            "Log_Write_Recovery", "Log_Age_AK", "Log_Age_AK2", "Log_Age_Rf",
            "Owner_Resolve_Fork", "Contact_Stay_12",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Recovery_Reject",
            "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c1 c2 r h0 h1 d1 d2 d3 n1 n2 rkp #q #p1 #p2 #a1 #a2 #k1 #k2.
      Created(r, d1, d2, d3) @ q
    & GenesisHead(r, h0, rkp) @ q
    & Pin(c1, r, h0) @ p1 & Pin(c2, r, h0) @ p2
    & AcceptNormal(c1, r, h0, 'remove', h(d2), d1) @ a1
    & AcceptNormal(c2, r, h0, 'remove', h(d2), d1) @ a2
    & h1 = h(<'rec', r, h0, 'remove', h(d2), d1>)
    & ContactRecovered(c1, r, h1, n1, rkp) @ k1
    & ContactRecovered(c2, r, h1, n2, rkp) @ k2
    & not (n1 = n2)
    & (All u #x #y. Step(u) @ x & Step(u) @ y & not (u = 'OR') & not (u = 'AR1') & not (u = 'CK') ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c r2 hh2 #y. Pin(c, r2, hh2) @ y ==> #y = #p1 | #y = #p2)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)
    & not (Ex k #x. RevPhrase(k) @ x)"
""",
    },
    {
        "name": "resolve_before_settling",
        "why": "a contact accepts resolve_fork before it has settled in the log",
        "model": FORK,
        "edits": [
            ("restriction Settled_Old",
             r"restriction Settled_Old:\n  \"[^\"]*\"\n", "", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_RECOVERY + [
            "Member_Remove_Default_2", "Log_Write_AK", "Log_Write_AK2",
            "Log_Write_Resolve", "Log_Age_AK", "Log_Age_AK2", "Log_Age_Rf",
            "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Resolve_Fork_2",
            "Contact_Accept_Resolve_Fork_Override",
            "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic=S]:
  exists-trace
  "Ex c r h0 d1 d2 d3 chosen rkp #q #p #k.
      Created(r, d1, d2, d3) @ q
    & GenesisHead(r, h0, rkp) @ q
    & Pin(c, r, h0) @ p
    & ContactResolved(c, r, h0, chosen, rkp) @ k
    & not (Ex #s. Old(h(<'rflog', h0>), <'resolve', r, h0, h(chosen), rkp>) @ s)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c2 r2 hh2 #y. Pin(c2, r2, hh2) @ y ==> #y = #p)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)
    & not (Ex k2v #x. RevPhrase(k2v) @ x)"
""",
    },
    {
        "name": "resolve_unlogged_branch",
        "why": "resolve_fork accepts a branch without checking that it was validly logged under the forked head",
        "model": FORK,
        "edits": [
            ("Device_Accept_Resolve_Fork_1 branch log premise",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?),\n      !LogAK\(h\(<'log', hh>\), chosen, csig1, csig2\),",
             r"\1,", 1),
            ("Device_Accept_Resolve_Fork_1 branch AK checks",
             r"(rule Device_Accept_Resolve_Fork_1:(?:(?!\nrule ).)*?)\n      Eq\(verify\(csig1, <'ed', chosen>, m1a1\), true\),\n      Eq\(verify\(csig2, <'ml', chosen>, m1a2\), true\),",
             r"\1", 1),
        ],
        "drop": FORK_POLICY + FORK_PHRASE + FORK_RECOVERY + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_1", "Member_Remove_Default_2",
            "Log_Write_AK", "Log_Write_AK2", "Log_Write_Resolve",
            "Log_Age_AK", "Log_Age_AK2",
            "Contact_Pin", "Contact_Stay_01", "Contact_Stay_12",
            "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
        ],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex o r h0 chosen d1 d2 d3 rkp #q #n #k.
      Created(r, d1, d2, d3) @ q
    & GenesisHead(r, h0, rkp) @ q
    & DeviceNew(d1) @ n
    & AcceptResolveBranch(o, r, h0, chosen, d1, rkp) @ k
    & not (Ex #l. LogValid(h(<'log', h0>), chosen, 'ak') @ l)
    & not (Ex d #x. RevA1(d) @ x) & not (Ex d #x. RevA2(d) @ x)
    & not (Ex k2v #x. RevPhrase(k2v) @ x)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)"
""",
    },
    {
        "name": "strict_policy_downgrade_single_ak",
        "why": "a strict policy downgrade accepts the same compromised member signing twice",
        "model": FORK,
        "edits": [
            ("Log_Write_AK2 distinct signers",
             r"(rule Log_Write_AK2:(?:(?!\nrule ).)*?), Neq\(s1, s2\)",
             r"\1", 1),
            ("Contact_Accept_Policy_Default distinct signers",
             r"(rule Contact_Accept_Policy_Default:(?:(?!\nrule ).)*?), Neq\(s1, s2\)",
             r"\1", 1),
        ],
        "drop": FORK_PHRASE + FORK_RECOVERY + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_1", "Member_Remove_Default_2",
            "Member_Policy_Default", "Member_Remove_Strict_1",
            "Log_Write_AK", "Log_Write_Resolve", "Log_Age_AK", "Log_Age_AK2",
            "Log_Age_Rf", "Owner_Resolve_Fork", "Contact_Stay_01",
            "Contact_Stay_12", "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Remove_Strict_1", "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r h0 h1 d1 d2 d3 #q #p #n #ps #k.
      Created(r, d1, d2, d3) @ q
    & Pin(c, r, h0) @ p
    & DeviceNew(d2) @ n
    & AcceptNormal(c, r, h0, 'policy', 'strict', d1) @ ps
    & h1 = h(<'rec', r, h0, 'policy', 'strict', d1>)
    & AcceptStrict2(c, r, h1, 'policy', 'default', d2, d2) @ k
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c2 r2 hh2 #y. Pin(c2, r2, hh2) @ y ==> #y = #p)
    & (All d #x. RevA1(d) @ x ==> d = d2) & (All d #x. RevA2(d) @ x ==> d = d2)
    & not (Ex k2v #x. RevPhrase(k2v) @ x)"
""",
    },
    {
        "name": "strict_policy_downgrade_nonmember",
        "why": "dropping InRing3 lets two non-member devices downgrade a strict ring to default",
        "model": FORK,
        "edits": [
            ("Contact_Accept_Policy_Default InRing3",
             r"(rule Contact_Accept_Policy_Default:(?:(?!\nrule ).)*?)      InRing3\(s1, m1, m2, m3\), InRing3\(s2, m1, m2, m3\),\n",
             r"\1", 1),
        ],
        "drop": FORK_PHRASE + FORK_RECOVERY + FORK_CONTACTS_RESOLVE + [
            "Member_Remove_Default_1", "Member_Remove_Default_2",
            "Member_Policy_Default", "Member_Remove_Strict_1",
            "Log_Write_AK", "Log_Write_Resolve", "Log_Age_AK", "Log_Age_AK2",
            "Log_Age_Rf", "Owner_Resolve_Fork", "Contact_Stay_01",
            "Contact_Stay_12", "Contact_Accept_Remove_Default_1",
            "Contact_Accept_Remove_Default_2",
            "Contact_Accept_Remove_Strict_1", "Device_Accept_Resolve_Fork_1",
        ],
        "lemma": """
lemma attack [heuristic=c]:
  exists-trace
  "Ex c r h0 h1 d1 d2 d3 o1 o2 #q #p #n1 #n2 #ps #k.
      Created(r, d1, d2, d3) @ q
    & Pin(c, r, h0) @ p
    & DeviceNew(o1) @ n1 & DeviceNew(o2) @ n2
    & AcceptNormal(c, r, h0, 'policy', 'strict', d1) @ ps
    & h1 = h(<'rec', r, h0, 'policy', 'strict', d1>)
    & AcceptStrict2(c, r, h1, 'policy', 'default', o1, o2) @ k
    & not (o1 = d1) & not (o1 = d2) & not (o1 = d3)
    & not (o2 = d1) & not (o2 = d2) & not (o2 = d3)
    & (All u #x #y. Step(u) @ x & Step(u) @ y ==> #x = #y)
    & (All r2 a b e #y. Created(r2, a, b, e) @ y ==> #y = #q)
    & (All c2 r2 hh2 #y. Pin(c2, r2, hh2) @ y ==> #y = #p)
    & not (Ex k2v #x. RevPhrase(k2v) @ x)"
""",
    },
    # H1: hybrid transfer handshake (hybrid-handshake.spthy, #41).
    {
        "name": "hybrid_skips_cpace_identity_check",
        "why": "omitting CPace shared.is_identity() lets DH_neutral break mailbox and PSK secrecy without knowing the code",
        "model": HYBRID,
        "edits": [
            ("skip Receiver CPace identity check",
             r"  --\[ Neq\(K_cpace, DH_neutral\),\n      ReceiverCPaceDone",
             "  --[ ReceiverCPaceDone", 1),
        ],
        "drop": [
            "Sender_CPace_Start", "Sender_CPace_Finish", "Sender_Confirm_Cert",
            "Receiver_Confirm_And_Noise1", "Sender_Noise2_Step1",
            "Sender_Noise2_Step2", "Receiver_Noise2_Recv1",
            "Receiver_Noise2_Recv2", "Receiver_Noise3_And_Kem",
            "Sender_Noise3_Recv", "Sender_Finish_Kem_And_Confirm",
            "Receiver_Complete", "Reveal_Static", "Reveal_Signing",
            "Reveal_Kem", "Reveal_Kem_Rand",
        ],
        "lemma": """
lemma attack [heuristic={cpace_tactic}]:
  exists-trace
  "Ex sid id_S id_R k_mb psk #t #i #k.
      TransferSetup(sid, id_S, id_R) @ t
    & ReceiverCPaceDone(id_R, sid, k_mb, psk) @ i
    & K(k_mb) @ k
    & not (Ex #r. RevCode(sid) @ r)
    & not (Ex role #r. RevClassicalEph(sid, role) @ r)"
""",
    },
    {
        "name": "hybrid_drops_kem_from_kdf",
        "why": "dropping ML-KEM shared secret from session_keys breaks post-quantum HNDL secrecy when classical secrets break",
        "model": HYBRID,
        "edits": [
            ("drop ~ss from Receiver k_i2r",
             r"k_i2r = kdf\('session_i2r', <h_final, ~ss>\)",
             "k_i2r = kdf('session_i2r', h_final)", 1),
            ("drop ss from Sender k_i2r",
             r"k_i2r = kdf\('session_i2r', <h_final, ss>\)",
             "k_i2r = kdf('session_i2r', h_final)", 1),
        ],
        "drop": [
            "Sender_Noise3_Recv", "Sender_Finish_Kem_And_Confirm",
            "Receiver_Complete", "Reveal_Code", "Reveal_Kem",
            "Reveal_Kem_Rand", "Reveal_Signing",
        ],
        "lemma": """
lemma attack [heuristic={hndl_mutant_tactic}]:
  exists-trace
  "Ex id_R id_S sid pk_s_S pk_k_S pk_s_R k_mb psk k_i2r k_r2i sas #t #d #sp #rp #s2 #i #k #r2 #r3 #r4.
      TransferSetup(sid, id_S, id_R) @ t
    & DeviceNew(id_S, pk_s_S, pk_k_S) @ d
    & SenderPaired(id_S, sid, id_R, pk_s_R, k_mb, psk) @ sp
    & ReceiverPaired(id_R, sid, id_S, pk_s_S, pk_k_S, k_mb, psk) @ rp
    & SenderNoise2Sent(id_S, sid) @ s2
    & ReceiverRunning(id_R, id_S, sid, pk_s_S, pk_k_S, k_i2r, k_r2i, sas) @ i
    & #sp < #i & #rp < #i & #s2 < #i
    & RevClassicalEph(sid, 'R_cpace') @ r2 & #i < #r2
    & RevClassicalEph(sid, 'R_noise') @ r3 & #i < #r3
    & RevStatic(id_R) @ r4 & #i < #r4
    & K(k_i2r) @ k
    & (All s1 a1 b1 #x. TransferSetup(s1, a1, b1) @ x ==> #x = #t)
    & (All s role #x #y. RevClassicalEph(s, role) @ x & RevClassicalEph(s, role) @ y ==> #x = #y)
    & (All x #a #b. RevStatic(x) @ a & RevStatic(x) @ b ==> #a = #b)
    & not (Ex #r. RevStatic(id_S) @ r)
    & not (Ex #r. RevClassicalEph(sid, 'S_cpace') @ r)
    & not (Ex #r. RevClassicalEph(sid, 'S_noise') @ r)"
""",
    },
    {
        "name": "hybrid_drops_psk_from_noise_hash",
        "why": "plain Noise XX without MixKeyAndHash(psk) leaves h_final public so breaking ML-KEM alone leaks session keys",
        "model": HYBRID,
        "edits": [
            ("drop temp_h from h6 in both Noise3 rules",
             r"h6 = h\(<h5, temp_h>\)",
             "h6 = h(<h5, 'no_psk'>)", 2),
        ],
        "drop": [
            "Sender_Noise3_Recv", "Sender_Finish_Kem_And_Confirm",
            "Receiver_Complete", "Reveal_Static", "Reveal_Signing",
            "Reveal_Code", "Reveal_Classical_Eph", "Reveal_Kem_Rand",
        ],
        "lemma": """
lemma attack [heuristic={hndl_mutant_tactic}]:
  exists-trace
  "Ex id_R id_S sid pk_s_S pk_k_S k_i2r k_r2i sas #t #i #r #k.
      TransferSetup(sid, id_S, id_R) @ t
    & ReceiverRunning(id_R, id_S, sid, pk_s_S, pk_k_S, k_i2r, k_r2i, sas) @ i
    & RevKem(id_S) @ r & #i < #r
    & K(k_i2r) @ k
    & (All s1 a1 b1 #x. TransferSetup(s1, a1, b1) @ x ==> #x = #t)"
""",
    },
    {
        "name": "hybrid_skips_remote_static_pin",
        "why": "skipping the Noise remote static key check against the verified certificate lets an attacker substitute a different static key",
        "model": HYBRID,
        "edits": [
            ("skip Eq(r_static, peer_pk_s) in Receiver_Noise2_Recv1",
             r"  --\[ Eq\(r_static, peer_pk_s\),\n      ReceiverNoiseStatic",
             "  --[ ReceiverNoiseStatic", 1),
        ],
        "drop": [
            "Sender_Noise2_Step1", "Sender_Noise2_Step2",
            "Receiver_Noise2_Recv2", "Receiver_Noise3_And_Kem",
            "Sender_Noise3_Recv", "Sender_Finish_Kem_And_Confirm",
            "Receiver_Complete", "Reveal_Kem_Rand",
        ],
        "lemma": """
lemma attack [heuristic={sanity_tactic}]:
  exists-trace
  "Ex id_S id_R sid peer_pk_s r_static #t #i.
      TransferSetup(sid, id_S, id_R) @ t
    & ReceiverNoiseStatic(id_R, sid, peer_pk_s, r_static) @ i
    & not (r_static = peer_pk_s)
    & not (Ex x #r. RevStatic(x) @ r)
    & not (Ex x #r. RevSign(x) @ r)
    & not (Ex x #r. RevKem(x) @ r)
    & not (Ex s #r. RevCode(s) @ r)
    & not (Ex s role #r. RevClassicalEph(s, role) @ r)"
""",
    },
    {
        "name": "hybrid_drops_kem_from_sas",
        "why": "omitting ML-KEM shared secret from SAS lets peers see identical verification words while holding different session keys",
        "model": HYBRID,
        "edits": [
            ("drop ~ss from Receiver sas",
             r"sas = kdf\('sas', <h_final, ~ss>\)",
             "sas = kdf('sas', h_final)", 1),
            ("drop ss from Sender sas",
             r"sas = kdf\('sas', <h_final, ss>\)",
             "sas = kdf('sas', h_final)", 1),
        ],
        "drop": [
            "Receiver_Complete", "Reveal_Code", "Reveal_Kem",
            "Reveal_Kem_Rand", "Reveal_Signing",
        ],
        "lemma": """
lemma attack [heuristic={hndl_mutant_tactic}]:
  exists-trace
  "Ex id_S id_R sid h_final pk_s_S pk_k_S pk_s_R k_mb psk k_i2r_S k_r2i_S k_i2r_R k_r2i_R sas #t #sp #rp #s2 #j #n3 #i #r2 #r3 #r4.
      TransferSetup(sid, id_S, id_R) @ t
    & SenderPaired(id_S, sid, id_R, pk_s_R, k_mb, psk) @ sp
    & ReceiverPaired(id_R, sid, id_S, pk_s_S, pk_k_S, k_mb, psk) @ rp
    & SenderNoise2Sent(id_S, sid) @ s2
    & ReceiverRunning(id_R, id_S, sid, pk_s_S, pk_k_S, k_i2r_R, k_r2i_R, sas) @ j
    & SenderNoise3Done(id_S, sid, h_final) @ n3
    & SenderComplete(id_S, id_R, sid, pk_s_R, k_i2r_S, k_r2i_S, sas) @ i
    & #sp < #j & #rp < #j & #s2 < #j & #j < #n3 & #n3 < #r2 & #n3 < #r3 & #n3 < #r4
    & not (k_i2r_S = k_i2r_R)
    & RevClassicalEph(sid, 'R_cpace') @ r2
    & RevClassicalEph(sid, 'R_noise') @ r3
    & RevStatic(id_R) @ r4
    & (All s1 a1 b1 #x. TransferSetup(s1, a1, b1) @ x ==> #x = #t)
    & (All s role #x #y. RevClassicalEph(s, role) @ x & RevClassicalEph(s, role) @ y ==> #x = #y)
    & (All x #a #b. RevStatic(x) @ a & RevStatic(x) @ b ==> #a = #b)
    & not (Ex #r. RevStatic(id_S) @ r)
    & not (Ex #r. RevClassicalEph(sid, 'S_cpace') @ r)
    & not (Ex #r. RevClassicalEph(sid, 'S_noise') @ r)"
""",
    },
    {
        "name": "hybrid_skips_key_confirmation",
        "why": "skipping the peer Confirm frame lets Receiver complete before Sender has derived the hybrid session keys",
        "model": HYBRID,
        "edits": [
            ("drop Confirm input from Receiver_Complete",
             r"rule Receiver_Complete:\n    \[ ReceiverWaitConfirm\(id_R, sid, peer_id, peer_pk_s, peer_pk_k, k_i2r, k_r2i, sas\),\n      In\(<'sconfirm_r2i', aead\(k_r2i, 'n0', 'confirm', 'empty'\)>\) \]",
             "rule Receiver_Complete:\n    [ ReceiverWaitConfirm(id_R, sid, peer_id, peer_pk_s, peer_pk_k, k_i2r, k_r2i, sas) ]", 1),
        ],
        "drop": ["Sender_Noise3_Recv", "Sender_Finish_Kem_And_Confirm"],
        "lemma": """
lemma attack [heuristic={sanity_tactic}]:
  exists-trace
  "Ex id_R id_S sid pk_s_S pk_k_S k_i2r k_r2i sas #t #i.
      TransferSetup(sid, id_S, id_R) @ t
    & ReceiverComplete(id_R, id_S, sid, pk_s_S, pk_k_S, k_i2r, k_r2i, sas) @ i
    & not (Ex x #r. RevStatic(x) @ r)
    & not (Ex x #r. RevSign(x) @ r)
    & not (Ex x #r. RevKem(x) @ r)
    & not (Ex s #r. RevCode(s) @ r)
    & not (Ex s role #r. RevClassicalEph(s, role) @ r)
    & not (Ex s #r. RevKemRand(s) @ r)"
""",
    },
    {
        "name": "hybrid_reuses_same_session_key_both_dirs",
        "why": "dropping directional domain separation collapses k_i2r and k_r2i to the same key",
        "model": HYBRID,
        "edits": [
            ("collapse k_r2i domain label to session_i2r",
             r"k_r2i = kdf\('session_r2i', <h_final, ~ss>\)",
             "k_r2i = kdf('session_i2r', <h_final, ~ss>)", 1),
            ("collapse Sender k_r2i domain label to session_i2r",
             r"k_r2i = kdf\('session_r2i', <h_final, ss>\)",
             "k_r2i = kdf('session_i2r', <h_final, ss>)", 1),
        ],
        "lemma": """
lemma attack [heuristic={sanity_tactic}]:
  exists-trace
  "Ex id_R id_S sid pk_s_S pk_k_S pk_s_R k_i2r sas #t #i #j.
      TransferSetup(sid, id_S, id_R) @ t
    & SenderComplete(id_S, id_R, sid, pk_s_R, k_i2r, k_i2r, sas) @ i
    & ReceiverComplete(id_R, id_S, sid, pk_s_S, pk_k_S, k_i2r, k_i2r, sas) @ j
    & not (Ex x #r. RevStatic(x) @ r)
    & not (Ex x #r. RevSign(x) @ r)
    & not (Ex x #r. RevKem(x) @ r)
    & not (Ex s #r. RevCode(s) @ r)
    & not (Ex s role #r. RevClassicalEph(s, role) @ r)
    & not (Ex s #r. RevKemRand(s) @ r)"
""",
    },
]


def mutate(text, mutant):
    for label, pattern, replacement, expected in mutant["edits"]:
        text, count = re.subn(pattern, replacement, text, flags=re.S)
        if count != expected:
            sys.exit(f"{mutant['name']}: edit '{label}' applied {count} times, "
                     f"expected {expected}; update mutants.py")
    for rule in mutant.get("drop", []):
        text, count = re.subn(r"\nrule %s:\n.*?(?=\n\n|\nrule )" % re.escape(rule), "", text, flags=re.S)
        if count != 1:
            sys.exit(f"{mutant['name']}: rule {rule} found {count} times; update mutants.py")
    first = re.search(r"^lemma ", text, re.M)
    cut = first.start() - 1 if first else -1
    if cut < 0 or "\nrestriction " in text[cut:]:
        sys.exit(f"{mutant['name']}: expected all lemmas after the rules and restrictions")
    return text[:cut] + "\n" + mutant["lemma"] + "\nend\n"


def main():
    tamarin = shlex.split(sys.argv[1]) if len(sys.argv) > 1 else ["tamarin-prover"]
    env = dict(os.environ, LANG="C.UTF-8")
    failed = 0
    ran = 0
    # FORMAL_MODELS (space separated file names) limits the run, as CI does
    # with one job per model.
    only = os.environ.get("FORMAL_MODELS", "").split()
    for mutant in MUTANTS:
        if only and os.path.basename(mutant["model"]) not in only:
            continue
        ran += 1
        with open(mutant["model"], encoding="utf-8") as f:
            text = mutate(f.read(), mutant)
        with tempfile.NamedTemporaryFile("w", suffix=".spthy", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        timed_out = False
        run = None
        try:
            deadline = time.monotonic() + TIMEOUT
            run = subprocess.run(
                tamarin + ["--derivcheck-timeout=0", "--prove=attack", path, "+RTS", "-M8G", "-RTS"],
                capture_output=True, text=True, env=env, timeout=TIMEOUT)
            out = run.stdout + run.stderr
            # Tamarin 1.12.0 enables GHC's threaded RTS (-N) by default
            # (-with-rtsopts=-N). On an observed nondeterministic
            # `tamarin-prover: <<loop>>` abort (upstream root cause
            # unconfirmed), retry once with single-threaded -N1 within the
            # remaining LEMMA_TIMEOUT budget (#569).
            if (
                (run.returncode != 0 or not re.search(r"^  attack \(exists-trace\): verified", out, re.M))
                and "tamarin-prover: <<loop>>" in out
            ):
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    print(
                        f"{mutant['name']}: tamarin hit <<loop>>, "
                        f"but {TIMEOUT}s budget is exhausted; not retrying"
                    )
                    out = "timed out"
                    timed_out = True
                else:
                    print(
                        f"{mutant['name']}: tamarin hit <<loop>>; "
                        f"retrying with +RTS -N1 -M8G -RTS ({remaining:.1f}s remaining)"
                    )
                    run = subprocess.run(
                        tamarin + ["--derivcheck-timeout=0", "--prove=attack", path, "+RTS", "-N1", "-M8G", "-RTS"],
                        capture_output=True, text=True, env=env, timeout=remaining)
                    out = run.stdout + run.stderr
        except subprocess.TimeoutExpired:
            out = "timed out"
            timed_out = True
        finally:
            os.unlink(path)
        wellformedness_failed = "wellformedness check failed" in out
        found = (
            not timed_out
            and run is not None
            and run.returncode == 0
            and not wellformedness_failed
            and re.search(r"^  attack \(exists-trace\): verified", out, re.M) is not None
        )
        status = (
            "attack found"
            if found
            else "NO ATTACK FOUND (wellformedness check failed)"
            if wellformedness_failed
            else "NO ATTACK FOUND"
        )
        print(f"{mutant['name']}: {status} ({mutant['why']})")
        if not found:
            failed = 1
            print(out[-3000:])
    if ran == 0:
        print(
            f"no mutants matched FORMAL_MODELS={os.environ.get('FORMAL_MODELS', '')!r}",
            file=sys.stderr,
        )
        failed = 1
    sys.exit(failed)


if __name__ == "__main__":
    main()
