// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-legal.mjs
//
// Tests for site/tools/legal.mjs and the generated legal notice pages
// (#1021): link allowlist, accessible mailto labels, Bidi safety, sequential
// headings, and 35-language parity without exposing personal email addresses.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { TAGS, file, isRtl, lint, page, shape } from "./legal.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const legalSrc = join(here, "..", "legal");
const PROJECT_EMAILS = new Set([
  "hello@totaldrop.app",
  "privacy@totaldrop.app",
  "security@totaldrop.app",
]);

test("legal lint allows verified internal, mailto, Cloudflare, and GitHub links", () => {
  const ok = [
    '<p class="eyebrow">Legal notices</p>',
    "<h1>Heading</h1>",
    '<p class="lead">Lead <a href="/privacy">privacy</a>.</p>',
    "<h2>Links</h2>",
    '<p><a href="mailto:hello@totaldrop.app">hello@totaldrop.app</a>, ' +
      '<a href="mailto:privacy@totaldrop.app">privacy@totaldrop.app</a>, ' +
      '<a href="mailto:security@totaldrop.app">security@totaldrop.app</a>, ' +
      '<a href="/.well-known/security.txt">security.txt</a>, ' +
      '<a href="https://www.cloudflare.com/privacypolicy/">privacy policy</a>, ' +
      '<a href="https://github.com/totaldrop-app/totaldrop">repo</a> and ' +
      '<a href="https://github.com/totaldrop-app/totaldrop/blob/main/LICENSING.md">LICENSING.md</a>.</p>',
  ].join("\n");
  assert.deepEqual(lint("en", ok), []);
});

test("legal lint rejects unexpected links, mismatched mailto, Bidi chars, and unescaped &", () => {
  for (const bad of [
    "mailto:alice@example.com",
    "mailto:maintainer@gmail.com",
    "https://example.com/",
    "/terms",
  ]) {
    const errs = lint("en", `<p><a href="${bad}">${bad.replace(/^mailto:/, "")}</a></p>`);
    assert.equal(errs.length, 1, bad);
    assert.match(errs[0], /attribute href=".*" is not allowed$/, bad);
  }
  assert.match(lint("en", '<p><a href="mailto:hello@totaldrop.app">other</a></p>')[0] ?? "", /link text must be/);
  assert.match(lint("en", '<p><a href="mailto:hello@totaldrop.app">hello@totaldrop.app</p>')[0] ?? "", /unclosed or nested/);
  assert.match(lint("en", "<p>bad\u202etext</p>")[0] ?? "", /invisible direction characters$/);
  assert.match(lint("en", "<p>a & b</p>")[0] ?? "", /unescaped &$/);
  assert.match(lint("en", '<h2 class="lead">Heading</h2>')[0] ?? "", /attribute class="lead" is not allowed$/);
});

test("legal page isolates mailto links and <em> paths on RTL pages", () => {
  const sample =
    '<p><a href="mailto:privacy@totaldrop.app">privacy@totaldrop.app</a>، ' +
    '<em>Siber Güvenlik Başkanlığı</em> · 15 CFR §742.15(b)(2).</p>';
  const rtlOut = page("ar", sample, {});
  assert.ok(rtlOut.includes('<a dir="ltr" href="mailto:privacy@totaldrop.app">privacy@totaldrop.app</a>'));
  assert.ok(rtlOut.includes('<em dir="ltr">Siber Güvenlik Başkanlığı</em>'));
  assert.ok(rtlOut.includes('<bdi dir="ltr">15 CFR §742.15(b)(2)</bdi>'));
  assert.ok(!rtlOut.includes('<a href="mailto:'));

  const citationSample = "<p>GDPR 6(1)(b) · KVKK 5(2)(ç) · 5(1) · (EU) 2021/821 · 2023/1154.</p>";
  const rtlCit = page("ar", citationSample, {});
  for (const full of ["6(1)(b)", "5(2)(ç)", "5(1)", "(EU) 2021/821", "2023/1154"]) {
    assert.ok(rtlCit.includes(`<bdi dir="ltr">${full}</bdi>`), `missing isolated ${full}`);
  }

  const ltrOut = page("en", sample, {});
  assert.ok(!ltrOut.includes('<a dir="ltr" href="mailto:'));
});

test("legal.mjs check passes with 35 languages, key disclosures, and zero unexpected emails", () => {
  const out = execFileSync(process.execPath, [join(here, "legal.mjs")], { encoding: "utf8" });
  assert.match(out, /^legal notices ok: 35 languages\n$/);
  assert.equal(TAGS.length, 35);

  const enHtml = readFileSync(join(legalSrc, "en.html"), "utf8");
  assert.match(enHtml, /^<p class="eyebrow">Legal notices · version 1 · 29 December 2026<\/p>\n/);
  assert.match(enHtml, /Ozan Özdil/);
  assert.match(enHtml, /Türkiye/);
  assert.match(enHtml, /15 CFR §742\.15\(b\)\(2\)/);
  assert.match(enHtml, /15 CFR §762\.6/);
  assert.match(enHtml, /external email providers/);
  assert.match(enHtml, /copyright and open-source licenses do not remove this status/);
  assert.match(enHtml, /29 December 2026/);
  assert.match(enHtml, /Law No\. 7590/);
  assert.match(enHtml, /15 January 2027/);
  assert.match(enHtml, /\(EU\) 2021\/821/);
  assert.match(enHtml, /\(EU\) 2024\/2847/);
  assert.match(enHtml, /\(EU\) 2022\/2065/);
  assert.match(enHtml, /not yet undergone an independent paid third-party security audit/);
  assert.match(enHtml, /do not constitute legal advice/);
  const enShape = shape(enHtml);
  assert.equal(enShape.blocks[1], "h1");
  assert.ok(!enShape.blocks.includes("h3"), "heading hierarchy stays sequential h1 -> h2");

  for (const tag of TAGS) {
    const srcHtml = readFileSync(join(legalSrc, `${tag}.html`), "utf8");
    const pubHtml = readFileSync(file(tag), "utf8");
    const rtl = isRtl(tag);
    for (const addr of PROJECT_EMAILS) {
      const expectedLink = rtl
        ? `<a dir="ltr" href="mailto:${addr}">${addr}</a>`
        : `<a href="mailto:${addr}">${addr}</a>`;
      assert.ok(pubHtml.includes(expectedLink), `${tag}: missing ${expectedLink}`);
    }
    for (const text of [srcHtml, pubHtml]) {
      const emails = text.match(/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+/g) ?? [];
      for (const found of emails) {
        assert.ok(PROJECT_EMAILS.has(found), `${tag}: unexpected email address ${found}`);
      }
      assert.doesNotMatch(text, /[\u200e\u200f\u061c\u202a-\u202e\u2066-\u2069]/);
    }
    if (rtl) {
      assert.match(pubHtml, new RegExp(`<html lang="${tag}" dir="rtl">`));
      assert.ok(!pubHtml.includes('<a href="mailto:'), `${tag}: unisolated mailto link on RTL page`);
    } else {
      assert.ok(!pubHtml.includes('<a dir="ltr" href="mailto:'), `${tag}: unexpected dir=ltr on LTR mailto link`);
    }
  }
});
