#!/usr/bin/env python3
"""Static checks of .github/workflows/release.yml (23-distribution.md §10,
FEAT-0347, unit R1).

    check-release-workflow.py .github/workflows/release.yml [--ci PATH]

The file is read with a strict YAML subset: block mappings and sequences,
plain or quoted scalars, `|` (and `|-`) blocks, and `[a, b]` lists for the
keys `needs` and `tags`. Anything else (anchors, aliases, tags, other flow
forms, `>` blocks, tabs, duplicate keys, a multi-line plain scalar, ...) is
an error: an unknown construct is never skipped.

The file is read as bytes and decoded as UTF-8, strictly (bytes that are not
UTF-8 are `FAIL parse`). Newlines are not translated, so a carriage return is
seen. Every character whose Unicode general category starts with `Z` or `C`,
other than the space and the line feed, is refused with `FAIL parse` and its
line number, comments included: a tab, a CR, U+2028, U+2029 and U+0085 (YAML
parsers and GitHub break a line there, this parser does not, so a key could
hide in a comment or a scalar), NBSP and the other Unicode spaces (Python's
`strip()` drops them, YAML keeps them), the other controls, the BOM, zero-width
and bidi characters.

Then the rules, one line `FAIL <rule>: <detail>` for each violation, exit 1
if there is any (2 for a usage error):

  a-top-permissions   the top-level `permissions` is exactly `contents: read`
  b-job-permissions   `contents: write` in `publish-release` only (and in
                      that job); `packages`/`id-token`/`attestations: write`
                      only in `publish-image` (FEAT-0348); no `write-all`,
                      no other write scope
  c-uses              every `uses` is actions/checkout, actions/upload-
                      artifact or actions/download-artifact at a 40-digit
                      lower-case SHA equal to the one ci.yml uses
  d-publish-gate      a job with a write permission `needs` scan and test,
                      has `environment: release`, an `if` that requires
                      `github.event_name == 'push'`,
                      `startsWith(github.ref, 'refs/tags/cirkalang-v')` and
                      `needs.plan.outputs.publish == 'true'` as `&&`
                      conjuncts (no `||`, no `!`), and nothing of `inputs.`
                      or `workflow_dispatch` in it
  e-triggers          `push` with `tags` (and nothing else) and
                      `workflow_dispatch` only
  f-concurrency       `concurrency.cancel-in-progress` is false, and no other
                      `cancel-in-progress` is true
  g-secrets-token     the word `secrets` nowhere (`secrets.X`, `secrets['X']`,
                      `toJSON(secrets)`, a key); outside a job with a write
                      permission and `plan`, the `github` context only as
                      `github.<name>` with <name> not `token` (any case,
                      white space around the dot allowed): an index
                      `github[...]`, `github.*` and a bare `github` (as in
                      `toJSON(github)`) count as a use of the token. It is
                      looked for inside every `${...}` and in the whole
                      value of every `if` (an expression without the `${...}`
                      too)
  h-if-functions      the `if` of a job with a write permission, of its steps
                      and of the jobs it (transitively) needs has none of
                      `always()`, `failure()`, `cancelled()`
  i-continue-on-error no `continue-on-error` at any level
  j-run-expressions   no `${{` in a `run`, `shell` or `working-directory`
                      value (on steps, in `defaults.run` of a job or of the
                      workflow)
  k-if-template       an `if` (of a job or a step) that has `${{` is exactly
                      one `${{ ... }}` (no text around it, no second one): on
                      GitHub anything else is a string, and a non-empty
                      string is true
  l-job-chain         `scan` `needs` `archives`, `test` `needs` `scan`, and
                      no job other than `publish-release` has an `if` (R8
                      relies on the chain; an `if: false` on `plan`,
                      `products` or `archives` would skip every later job and
                      leave a green run with nothing built: fail-safe but
                      silent)
  m-key-case          every key of a structural mapping is lower case: the
                      top level, everything under `on`, the job ids and each
                      job's mapping, `permissions`, `defaults` (and
                      `defaults.run`), `concurrency`, `environment`,
                      `strategy`, and each step's mapping. The keys of `env`,
                      `with` and `outputs` are names the workflow chooses and
                      are still exempt from the lower-case rule (r and t
                      restrict them to closed lists). The rule does not depend on how GitHub
                      treats the case of keys: a key that is not lower case
                      is refused, so that no other rule can be missed by it
  n-container-services no job has a `container` or `services` key (any case,
                      any value): either would run the steps, or run next to
                      them, in an image of anyone's choosing
  o-runs-on           every job's `runs-on` is a plain string in RUNNERS (today
                      `ubuntu-24.04` only; a later unit that needs another
                      hosted runner adds it there). Refused: any other name
                      (`self-hosted`, `ubuntu-latest`, ...), a list, a mapping
                      (`group:`/`labels:`), any `${{`, an empty value, and a
                      missing `runs-on`
  p-shell             a step's `shell` and a job's `defaults.run.shell` are
                      absent or exactly `bash`; the workflow's
                      `defaults.run.shell` is present and exactly `bash`
                      (without it GitHub runs `bash -e {0}`, with no
                      `pipefail`). GitHub runs `bash` as `bash --noprofile
                      --norc -eo pipefail {0}`; any other value is a custom
                      command (`bash -c true {0}` makes every step a no-op
                      that passes, `bash {0}` drops `-e` and `pipefail`), so
                      `sh`, `pwsh`, `python`, `Bash` and those two fail
  q-step-if           no step of any job has an `if`, with or without `${{`:
                      `if: false` skips the step (the check of the sums of
                      `publish-release`, a stub of `scan`) and the job still
                      passes. A later unit that needs a step `if` changes this
                      rule. (l-job-chain keeps the job `if` off every job but `publish-release`)
  r-env-names         every name in an `env` mapping (the workflow's, a job's,
                      a step's) is in ENV_NAMES, compared exactly (today
                      `GH_TOKEN`, `GH_REPO`, `TAG`, `VERSION`, `LATEST`; a
                      later unit that needs a name adds it there). bash reads
                      `BASH_ENV` and `SHELLOPTS` before the script, so an
                      `env` entry could make every `shell: bash` step exit 0
                      without running; `PATH` and the like are as bad. An
                      `env` that is not a mapping is refused
  s-env-files         no `run` text mentions `GITHUB_ENV` or `GITHUB_PATH`, in
                      any case: a step that writes there changes the
                      environment or the `PATH` of the later steps. A textual
                      guard: it matches the text of `run` and guards against
                      accidents, not against a `run` that builds the name
                      indirectly (a `run` can do anything, and its text is
                      reviewed)
  t-with-keys         a step's `with` keys are in the list of that action
                      (WITH_KEYS: checkout `fetch-depth` and
                      `persist-credentials`; download-artifact `name` and
                      `path`; upload-artifact `name`, `path` and
                      `if-no-files-found`), compared exactly. So `repository`,
                      `ref`, `token`, `ssh-key`, `run-id`, `github-token`,
                      `pattern` ... are refused until a unit adds them:
                      release.yml builds its own products, so a download from
                      another run must not pass
  u-no-stand-ins      no key or value holds the word `stand-in` or `stand-ins`
                      (any case, `-`, `_`, a space or nothing between the parts;
                      not inside a longer word: `outstanding` and `long-standing`
                      are fine) or the
                      name DIST_SCAN_PY_FOR_TESTS. scripts/dist-scan-archives.sh
                      runs another scan than scripts/dist-scan.py when that
                      variable is set (its tests). Its stand-in mode (lists made
                      from the archives, `--allow-stand-ins`) no longer exists
                      (FEAT-0347 R7b2: the scan is always strict, with R7's
                      lists); the rule stays as a guard, so that no such mode
                      or option comes back into release.yml.
                      A release must use neither: the text is looked for in every
                      key and value, `run` text included. Like s-env-files it
                      guards against accidents, not against a `run` that builds
                      the word indirectly
"""

import os
import re
import sys
import unicodedata

WRITERS_OK = {
    "contents": {"publish-release"},
    "packages": {"publish-image"},
    "id-token": {"publish-image"},
    "attestations": {"publish-image"},
}
RUNNERS = ("ubuntu-24.04",)
ENV_NAMES = ("GH_TOKEN", "GH_REPO", "TAG", "VERSION", "LATEST")
WITH_KEYS = {
    "actions/checkout": ("fetch-depth", "persist-credentials"),
    "actions/download-artifact": ("name", "path"),
    "actions/upload-artifact": ("name", "path", "if-no-files-found"),
}
ENV_FILE_RE = re.compile(r"GITHUB_(?:ENV|PATH)", re.I)
# `stand-in` as a word: `outstanding` and `long-standing` are not one.
STAND_IN_RE = re.compile(r"(?<![a-z0-9])stand[-_ ]?ins?(?![a-z0-9])|DIST_SCAN_PY_FOR_TESTS", re.I | re.A)
ACTIONS = ("actions/checkout", "actions/upload-artifact", "actions/download-artifact")
FLOW_KEYS = ("needs", "tags")
KEY_RE = re.compile(r"([A-Za-z0-9_][A-Za-z0-9_.-]*):(?: +(.*))?")
USES_RE = re.compile(r"([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)@([0-9a-f]{40})")
STATUS_FN_RE = re.compile(r"\b(always|failure|cancelled)\s*\(", re.I)
NEED_PUSH = "github.event_name=='push'"
NEED_TAG = "startsWith(github.ref,'refs/tags/cirkalang-v')"
NEED_PUBLISH = "needs.plan.outputs.publish=='true'"
SECRETS_RE = re.compile(r"\bsecrets\b", re.I)
GITHUB_RE = re.compile(r"\bgithub\b(?:\s*\.\s*([A-Za-z_][A-Za-z0-9_-]*))?", re.I)
EXPR_KEYS = ("run", "shell", "working-directory")


def whole(rx, text):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it)."""
    if isinstance(rx, str):
        rx = re.compile(rx)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


class YamlError(Exception):
    pass


# ---- the strict YAML subset ----


def strip_comment(s):
    """The text of an inline value without a trailing ` # comment`."""
    quote = None
    for i, c in enumerate(s):
        if quote:
            if c == quote:
                quote = None
        elif c in "\"'" and i == 0:
            quote = c
        elif c == "#" and (i == 0 or s[i - 1] == " "):
            return s[:i].rstrip()
    return s.rstrip()


ITEM_RE = re.compile(
    r"""\s*("(?:[^"\\]|\\["\\/nt])*"|'(?:[^']|'')*'|[^\s,\[\]{}"'&*!|>#%@`?-][^,\[\]{}"'#]*)"""
)


def flow_list(inner, where):
    """The items of `[a, "b"]`: quoted or plain scalars, no nesting."""
    if not inner.strip():
        return []
    items, pos = [], 0
    while True:
        m = ITEM_RE.match(inner, pos)
        if not m:
            raise YamlError(f"{where}: an unsupported flow list")
        items.append(scalar(m.group(1).strip(), where, None))
        pos = m.end()
        while pos < len(inner) and inner[pos] == " ":
            pos += 1
        if pos == len(inner):
            return items
        if inner[pos] != ",":
            raise YamlError(f"{where}: an unsupported flow list")
        pos += 1


def scalar(text, where, key):
    """One inline value: a quoted or plain scalar (or a flow list for the
    keys that may have one)."""
    if text.startswith('"'):
        m = whole(r'"((?:[^"\\]|\\["\\/nt])*)"', text)
        if not m:
            raise YamlError(f"{where}: an unsupported double-quoted scalar")
        return re.sub(
            r'\\(["\\/nt])',
            lambda g: {"n": "\n", "t": "\t"}.get(g.group(1), g.group(1)),
            m.group(1),
        )
    if text.startswith("'"):
        m = whole(r"'((?:[^']|'')*)'", text)
        if not m:
            raise YamlError(f"{where}: an unsupported single-quoted scalar")
        return m.group(1).replace("''", "'")
    if text.startswith("["):
        if key not in FLOW_KEYS:
            raise YamlError(f"{where}: a flow list is only allowed for {FLOW_KEYS}")
        if not text.endswith("]"):
            raise YamlError(f"{where}: an unterminated flow list")
        return flow_list(text[1:-1], where)
    if text[0] in "{&*!>%@`?|#" or text.startswith("- ") or text == "-":
        raise YamlError(f"{where}: an unsupported construct {text[0]!r} (anchor, alias, tag, flow or block form)")
    if ": " in text or text.endswith(":"):
        raise YamlError(f"{where}: a plain scalar with a colon ({text!r}); quote it")
    return text


class Parser:
    def __init__(self, text):
        for n, line in enumerate(text.split("\n"), 1):
            for c in line:
                if c == "\t":
                    raise YamlError(f"line {n}: a tab character (only spaces are allowed)")
                if c == "\r":
                    raise YamlError(f"line {n}: a carriage return")
                if c != " " and unicodedata.category(c)[0] in "ZC":
                    raise YamlError(
                        f"line {n}: the character U+{ord(c):04X} ({unicodedata.name(c, 'unnamed')}) "
                        "is a line break, a space or an invisible character (only the space is allowed)"
                    )
        self.lines = text.split("\n")
        self.i = 0

    def where(self, i=None):
        return f"line {(self.i if i is None else i) + 1}"

    def significant(self):
        """Skip blank and comment lines; the index of the next line, or None."""
        while self.i < len(self.lines):
            s = self.lines[self.i].strip()
            if s and not s.startswith("#"):
                return self.i
            self.i += 1
        return None

    @staticmethod
    def indent(line):
        return len(line) - len(line.lstrip(" "))

    def parse(self):
        if self.significant() is None:
            raise YamlError("the file is empty")
        node = self.block(0)
        if self.significant() is not None:
            raise YamlError(f"{self.where()}: unexpected indentation or content")
        return node

    def block(self, min_indent):
        i = self.significant()
        ind = self.indent(self.lines[i])
        if ind < min_indent:
            raise YamlError(f"{self.where()}: expected a block")
        body = self.lines[i].strip()
        if body == "-" or body.startswith("- "):
            return self.sequence(ind)
        return self.mapping(ind)

    def sequence(self, ind):
        out = []
        while True:
            i = self.significant()
            if i is None:
                return out
            line = self.lines[i]
            if self.indent(line) != ind or not (
                line.strip() == "-" or line.strip().startswith("- ")
            ):
                return out
            rest = line[ind + 1 :]
            if not rest.strip():
                raise YamlError(f"{self.where()}: an empty or nested sequence item")
            gap = len(rest) - len(rest.lstrip(" "))
            item_ind = ind + 1 + gap
            item = rest.lstrip(" ")
            if item.startswith("- ") or item == "-":
                raise YamlError(f"{self.where()}: a nested sequence")
            # Re-read the line as if it were an ordinary line of the item.
            self.lines[i] = " " * item_ind + item
            if whole(KEY_RE, item):
                out.append(self.mapping(item_ind))
            else:
                self.i += 1
                out.append(scalar(strip_comment(item), self.where(i), None))

    def mapping(self, ind):
        out = {}
        while True:
            i = self.significant()
            if i is None:
                return out
            line = self.lines[i]
            cur = self.indent(line)
            if cur < ind:
                return out
            if cur > ind:
                raise YamlError(f"{self.where()}: unexpected indentation")
            body = line.strip()
            if body == "-" or body.startswith("- "):
                raise YamlError(f"{self.where()}: a sequence where a key was expected")
            m = whole(KEY_RE, body)
            if not m:
                raise YamlError(f"{self.where()}: not a plain `key: value` line: {body!r}")
            key = body[: body.index(":")]
            if key in out:
                raise YamlError(f"{self.where()}: duplicate key {key!r}")
            value = strip_comment(body[len(key) + 1 :].lstrip(" "))
            self.i += 1
            if value == "":
                j = self.significant()
                if j is not None and self.indent(self.lines[j]) > ind:
                    out[key] = self.block(ind + 1)
                else:
                    out[key] = None
            elif value in ("|", "|-"):
                out[key] = self.literal(ind, value == "|-")
            else:
                out[key] = scalar(value, self.where(i), key)

    def literal(self, ind, strip):
        """A `|` block: the lines indented more than its key."""
        body = []
        first = None
        while self.i < len(self.lines):
            line = self.lines[self.i]
            if line.strip() == "":
                body.append("")
                self.i += 1
                continue
            cur = self.indent(line)
            if cur <= ind:
                break
            if first is None:
                first = cur
            if cur < first:
                raise YamlError(f"{self.where()}: a block line indented less than the first")
            body.append(line[first:])
            self.i += 1
        while body and body[-1] == "":
            body.pop()
        if first is None:
            raise YamlError(f"{self.where()}: an empty `|` block")
        text = "\n".join(body)
        return text if strip else text + "\n"


# ---- walking the parsed tree ----


def walk(node, path=()):
    """Every (path, key, value) of every mapping, and (path, None, item) of
    every scalar in a list."""
    if isinstance(node, dict):
        for k, v in node.items():
            yield path, k, v
            yield from walk(v, path + (k,))
    elif isinstance(node, list):
        for n, v in enumerate(node):
            if not isinstance(v, (dict, list)):
                yield path, None, v
            yield from walk(v, path + (n,))


def strings(node):
    """Every key and every string value below node."""
    if isinstance(node, dict):
        for k, v in node.items():
            yield k
            yield from strings(v)
    elif isinstance(node, list):
        for v in node:
            yield from strings(v)
    elif isinstance(node, str):
        yield node


def expressions(text):
    """The text of each `${{ }}` in text, found as GitHub finds them: an
    expression ends at the first `}}` outside a string literal, where each `'`
    opens or closes one (the escape `''` inside a literal toggles twice, so it
    stays inside), and one that does not end runs to the end of the text."""
    out = []
    i = text.find("${{")
    while i >= 0:
        start = k = i + 3
        end = len(text)
        in_string = False
        while k < len(text):
            if text[k] == "'":
                in_string = not in_string
            elif not in_string and text.startswith("}}", k):
                end = k
                break
            k += 1
        out.append(text[start:end])
        i = text.find("${{", end + 2) if end < len(text) else -1
    return out


def github_misuse(node):
    """The expressions below node that use the `github` context other than
    as `github.<name>` with <name> not `token`: an index, `github.*`, a bare
    `github`, or `github.token`. The expressions are the text inside every
    `${{ }}` and the whole value of every `if`."""
    exprs = []

    def scan(n, key):
        if isinstance(n, dict):
            for k, v in n.items():
                exprs.extend(expressions(k))
                scan(v, k)
        elif isinstance(n, list):
            for v in n:
                scan(v, key)
        elif isinstance(n, str):
            exprs.extend(expressions(n))
            if key == "if":
                exprs.append(n)

    scan(node, None)
    bad = []
    for e in exprs:
        for m in GITHUB_RE.finditer(e):
            if m.group(1) is None or m.group(1).lower() == "token":
                bad.append(e.strip())
                break
    return bad


def as_list(v):
    if v is None:
        return []
    return v if isinstance(v, list) else [v]


def writes(perms):
    """The scopes a `permissions` value grants write to ('*' for write-all)."""
    if isinstance(perms, str):
        return ["*"] if perms == "write-all" else []
    if isinstance(perms, dict):
        return [k for k, v in perms.items() if v == "write"]
    return []


def conjuncts(expr):
    """The top-level `&&` parts of an expression with no whitespace."""
    parts, depth, quote, cur = [], 0, None, ""
    i = 0
    while i < len(expr):
        c = expr[i]
        if quote:
            if c == quote:
                quote = None
        elif c in "'\"":
            quote = c
        elif c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif c == "&" and expr[i : i + 2] == "&&" and depth == 0:
            parts.append(cur)
            cur = ""
            i += 2
            continue
        cur += c
        i += 1
    parts.append(cur)
    return parts


def squash(expr):
    """The expression without whitespace outside quotes, and without a
    wrapping `${{ }}`."""
    expr = expr.strip()
    if expr.startswith("${{") and expr.endswith("}}"):
        expr = expr[3:-2]
    out, quote = "", None
    for c in expr:
        if quote:
            out += c
            if c == quote:
                quote = None
        elif c in "'\"":
            quote = c
            out += c
        elif not c.isspace():
            out += c
    return out


def env_is_release(env):
    if isinstance(env, str):
        return env == "release"
    return isinstance(env, dict) and env.get("name") == "release"


def needs_closure(jobs, names):
    seen, todo = set(), list(names)
    while todo:
        for d in as_list(jobs.get(todo.pop(), {}).get("needs")):
            if d not in seen:
                seen.add(d)
                todo.append(d)
    return seen


def ci_pins(path):
    """action -> the set of SHAs ci.yml uses for it."""
    pins = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            m = re.match(r"\s*(?:-\s+)?uses:\s*([A-Za-z0-9_./-]+)@([0-9a-f]{40})\b", line)
            if m:
                pins.setdefault(m.group(1), set()).add(m.group(2))
    return pins


# ---- the rules ----


def check(doc, ci_path):
    fails = []

    def fail(rule, detail):
        fails.append(f"FAIL {rule}: {detail}")

    if not isinstance(doc, dict):
        return ["FAIL parse: the top level is not a mapping"]
    jobs = doc.get("jobs")
    if not isinstance(jobs, dict) or not jobs:
        fail("parse", "no `jobs` mapping")
        jobs = {}
    for name, job in jobs.items():
        if not isinstance(job, dict):
            fail("parse", f"job {name} is not a mapping")
    jobs = {n: j for n, j in jobs.items() if isinstance(j, dict)}

    # a
    if doc.get("permissions") != {"contents": "read"}:
        fail("a-top-permissions", f"the top-level permissions are {doc.get('permissions')!r}, not exactly contents: read")

    # b
    have_contents_write = []
    for name, job in jobs.items():
        perms = job.get("permissions")
        if perms is None:
            continue
        if isinstance(perms, str):
            if perms not in ("read-all",):
                fail("b-job-permissions", f"job {name}: permissions {perms!r}")
            continue
        if not isinstance(perms, dict):
            fail("b-job-permissions", f"job {name}: permissions are not a mapping")
            continue
        for scope, value in perms.items():
            if value not in ("read", "write", "none"):
                fail("b-job-permissions", f"job {name}: {scope}: {value!r}")
            elif value == "write":
                if scope in WRITERS_OK:
                    if name not in WRITERS_OK[scope]:
                        fail("b-job-permissions", f"job {name}: {scope}: write (only {sorted(WRITERS_OK[scope])[0]} may)")
                    elif scope == "contents":
                        have_contents_write.append(name)
                else:
                    fail("b-job-permissions", f"job {name}: {scope}: write is not allowed anywhere")
    if have_contents_write != ["publish-release"]:
        fail("b-job-permissions", f"`contents: write` must be in exactly one job, publish-release; found in {have_contents_write}")

    # c
    pins = ci_pins(ci_path)
    uses_all = [(p, v) for p, k, v in walk(doc) if k == "uses"]
    for path, v in uses_all:
        m = whole(USES_RE, v) if isinstance(v, str) else None
        where = "/".join(str(x) for x in path)
        if not m:
            fail("c-uses", f"{where}: {v!r} is not <owner>/<name>@<40 lower-case hex digits>")
        elif m.group(1) not in ACTIONS:
            fail("c-uses", f"{where}: {m.group(1)} is not one of {', '.join(ACTIONS)}")
        elif m.group(2) not in pins.get(m.group(1), set()):
            fail("c-uses", f"{where}: {m.group(1)}@{m.group(2)} differs from the SHA ci.yml uses {sorted(pins.get(m.group(1), []))}")
    for action in ACTIONS:
        if len(pins.get(action, set())) > 1:
            fail("c-uses", f"ci.yml uses {action} at more than one SHA")

    # d
    writers = [n for n, j in jobs.items() if writes(j.get("permissions"))]
    for name in writers:
        job = jobs[name]
        needs = as_list(job.get("needs"))
        for need in ("scan", "test"):
            if need not in needs:
                fail("d-publish-gate", f"job {name}: needs {needs} lacks {need}")
        if not env_is_release(job.get("environment")):
            fail("d-publish-gate", f"job {name}: environment is not release")
        cond = job.get("if")
        if not isinstance(cond, str):
            fail("d-publish-gate", f"job {name}: no `if`")
            continue
        sq = squash(cond)
        if "||" in sq or "!" in sq:
            fail("d-publish-gate", f"job {name}: the `if` has `||` or `!`: {cond!r}")
        if "inputs." in sq or "workflow_dispatch" in sq:
            fail("d-publish-gate", f"job {name}: the `if` mentions inputs or workflow_dispatch: {cond!r}")
        parts = conjuncts(sq)
        for need in (NEED_PUSH, NEED_TAG, NEED_PUBLISH):
            if need not in parts:
                fail("d-publish-gate", f"job {name}: the `if` lacks the conjunct {need} in {cond!r}")

    # e
    on = doc.get("on")
    if not isinstance(on, dict):
        fail("e-triggers", f"`on` is {on!r}, not a mapping")
    else:
        for trig in on:
            if trig not in ("push", "workflow_dispatch"):
                fail("e-triggers", f"trigger {trig} is not allowed")
        push = on.get("push")
        if not isinstance(push, dict) or push.get("tags") != ["cirkalang-v*"] or set(push) != {"tags"}:
            fail("e-triggers", f"push must have exactly `tags: [cirkalang-v*]`, has {push!r}")
        if "workflow_dispatch" not in on:
            fail("e-triggers", "no workflow_dispatch trigger")

    # f
    conc = doc.get("concurrency")
    if not isinstance(conc, dict) or conc.get("cancel-in-progress") != "false":
        fail("f-concurrency", f"concurrency is {conc!r}: cancel-in-progress must be false")
    for path, k, v in walk(doc):
        if k == "cancel-in-progress" and v != "false":
            fail("f-concurrency", f"{'/'.join(str(x) for x in path)}: cancel-in-progress: {v!r}")

    # g
    for s in strings(doc):
        if SECRETS_RE.search(s):
            fail("g-secrets-token", f"`secrets` in {s!r}")
    for path, k, v in walk(doc):
        if k == "secrets":
            fail("g-secrets-token", f"a `secrets` key at {'/'.join(str(x) for x in path)}")
    for key in doc:
        if key != "jobs":
            for e in github_misuse(doc[key]):
                fail("g-secrets-token", f"the github context other than github.<name> (or github.token) outside a job, in `{key}`: {e!r}")
    for name, job in jobs.items():
        if name != "plan" and name not in writers:
            for e in github_misuse(job):
                fail("g-secrets-token", f"job {name} uses the github context other than as github.<name> (not token), and has no write permission and is not plan: {e!r}")

    # h
    gated = set(writers) | needs_closure(jobs, writers)
    for name in sorted(gated):
        job = jobs.get(name)
        if not job:
            continue
        conds = [("job", job.get("if"))]
        if name in writers:
            conds += [(f"step {n}", s.get("if")) for n, s in enumerate(as_list(job.get("steps"))) if isinstance(s, dict)]
        for what, cond in conds:
            if isinstance(cond, str) and STATUS_FN_RE.search(cond):
                fail("h-if-functions", f"job {name}, {what}: the `if` has always(), failure() or cancelled(): {cond!r}")

    # i
    for path, k, v in walk(doc):
        if k == "continue-on-error":
            fail("i-continue-on-error", f"continue-on-error at {'/'.join(str(x) for x in path)}")

    # j
    for path, k, v in walk(doc):
        if k in EXPR_KEYS and isinstance(v, str) and "${{" in v:
            fail("j-run-expressions", f"`${{{{` in a {k} value at {'/'.join(str(x) for x in path)}: pass it through env")

    # k
    for name, job in jobs.items():
        conds = [("job", job.get("if"))]
        conds += [(f"step {n}", s.get("if")) for n, s in enumerate(as_list(job.get("steps"))) if isinstance(s, dict)]
        for what, cond in conds:
            if isinstance(cond, str) and "${{" in cond:
                text = cond.strip()
                inner = text[3:-2]
                if not (text.startswith("${{") and text.endswith("}}") and len(text) >= 5) or "${{" in inner or "}}" in inner:
                    fail("k-if-template", f"job {name}, {what}: the `if` is a string template, not one `${{{{ }}}}`: {cond!r}")

    # l
    for name, dep in (("scan", "archives"), ("test", "scan")):
        job = jobs.get(name)
        if job is None:
            fail("l-job-chain", f"no job {name}")
            continue
        if dep not in as_list(job.get("needs")):
            fail("l-job-chain", f"job {name}: needs {as_list(job.get('needs'))} lacks {dep}")

    for name, job in jobs.items():
        if name != "publish-release" and isinstance(job, dict) and "if" in job:
            fail("l-job-chain", f"job {name} has an `if`: {job['if']!r}")

    # m
    def lower(where, mapping):
        if isinstance(mapping, dict):
            for k in mapping:
                if k != k.lower():
                    fail("m-key-case", f"{where}: the key {k!r} is not lower case")

    def lower_all(where, node):
        lower(where, node)
        if isinstance(node, dict):
            for k, v in node.items():
                lower_all(f"{where}/{k}", v)
        elif isinstance(node, list):
            for n, v in enumerate(node):
                lower_all(f"{where}/{n}", v)

    def structural(where, m):
        """The keys of a mapping with permissions, defaults, concurrency,
        environment and strategy below it (env, with, outputs exempt)."""
        lower(where, m)
        if not isinstance(m, dict):
            return
        for sub in ("permissions", "defaults", "concurrency", "environment", "strategy"):
            lower(f"{where}/{sub}", m.get(sub))
        if isinstance(m.get("defaults"), dict):
            lower(f"{where}/defaults/run", m["defaults"].get("run"))

    structural("top level", doc)
    lower_all("on", doc.get("on"))
    for name, job in jobs.items():
        structural(f"job {name}", job)
        for n, step in enumerate(as_list(job.get("steps"))):
            lower(f"job {name}, step {n}", step)
    raw_jobs = doc.get("jobs")
    if isinstance(raw_jobs, dict):
        lower("jobs", raw_jobs)

    # n
    for name, job in jobs.items():
        for key in job:
            if key.lower() in ("container", "services"):
                fail("n-container-services", f"job {name} has `{key}`: the steps would run in, or next to, an image of anyone's choosing")

    # o
    for name, job in jobs.items():
        if "runs-on" not in job:
            fail("o-runs-on", f"job {name} has no `runs-on`")
            continue
        runner = job["runs-on"]
        if not isinstance(runner, str):
            fail("o-runs-on", f"job {name}: runs-on is {runner!r}, not a plain string")
        elif "${{" in runner or runner not in RUNNERS:
            fail("o-runs-on", f"job {name}: runs-on is {runner!r}, not one of {', '.join(RUNNERS)}")

    # p
    def shells(where, mapping):
        if isinstance(mapping, dict):
            for key, value in mapping.items():
                if key.lower() == "shell" and value != "bash":
                    fail("p-shell", f"{where}: shell is {value!r}, not exactly bash")

    def defaults_run(where, mapping):
        if not isinstance(mapping, dict):
            return
        for dkey, dval in mapping.items():
            if dkey.lower() == "defaults" and isinstance(dval, dict):
                for rkey, rval in dval.items():
                    if rkey.lower() == "run":
                        shells(f"{where} defaults.run", rval)

    defaults_run("the workflow", doc)
    top_shells = [
        rv.get(sk)
        for dk, dv in doc.items()
        if dk.lower() == "defaults" and isinstance(dv, dict)
        for rk, rv in dv.items()
        if rk.lower() == "run" and isinstance(rv, dict)
        for sk in rv
        if sk.lower() == "shell"
    ]
    if not top_shells:
        fail("p-shell", "the workflow has no `defaults.run.shell: bash` (GitHub would run `bash -e {0}`, with no pipefail)")
    for name, job in jobs.items():
        defaults_run(f"job {name}", job)
        for n, step in enumerate(as_list(job.get("steps"))):
            shells(f"job {name}, step {n}", step)

    # q
    for name, job in jobs.items():
        for n, step in enumerate(as_list(job.get("steps"))):
            if isinstance(step, dict) and any(k.lower() == "if" for k in step):
                fail("q-step-if", f"job {name}, step {n} has an `if`: a skipped step would not stop the job")

    # r
    def env_names(where, mapping):
        if not isinstance(mapping, dict):
            return
        for key, env in mapping.items():
            if key.lower() != "env":
                continue
            if env is None:
                continue
            if not isinstance(env, dict):
                fail("r-env-names", f"{where}: `env` is {env!r}, not a mapping")
                continue
            for var in env:
                if var not in ENV_NAMES:
                    fail("r-env-names", f"{where}: the env name {var!r} is not one of {', '.join(ENV_NAMES)}")

    env_names("the workflow", doc)
    for name, job in jobs.items():
        env_names(f"job {name}", job)
        for n, step in enumerate(as_list(job.get("steps"))):
            env_names(f"job {name}, step {n}", step)

    # s
    for path, k, v in walk(doc):
        if k == "run" and isinstance(v, str):
            m = ENV_FILE_RE.search(v)
            if m:
                fail("s-env-files", f"{'/'.join(str(x) for x in path)}: the run text mentions {m.group(0)}: a write there changes the environment or PATH of later steps")

    # t
    for name, job in jobs.items():
        for n, step in enumerate(as_list(job.get("steps"))):
            if not isinstance(step, dict):
                continue
            for key, withs in step.items():
                if key.lower() != "with":
                    continue
                where = f"job {name}, step {n}"
                uses = step.get("uses")
                m = re.match(r"([^@\s]+)@", uses) if isinstance(uses, str) else None
                if m is None:
                    fail("t-with-keys", f"{where}: a `with` on a step without a `uses@` (c-uses judges the `uses`)")
                elif m.group(1) in WITH_KEYS:
                    if withs is None:
                        continue
                    if not isinstance(withs, dict):
                        fail("t-with-keys", f"{where}: `with` is {withs!r}, not a mapping")
                        continue
                    for wk in withs:
                        if wk not in WITH_KEYS[m.group(1)]:
                            fail("t-with-keys", f"{where}: the `with` key {wk!r} is not one of {', '.join(WITH_KEYS[m.group(1)])} for {m.group(1)}")

    # u
    for s in strings(doc):
        m = STAND_IN_RE.search(s)
        if m:
            line = s[s.rfind("\n", 0, m.start()) + 1 :].split("\n", 1)[0].strip()
            fail("u-no-stand-ins", f"{m.group(0)!r} in the line {line[:100]!r}: a release never scans with stand-ins or another scan")

    return fails


def main(argv):
    args = argv[1:]
    ci = None
    if "--ci" in args:
        n = args.index("--ci")
        if n + 1 >= len(args):
            print("usage: check-release-workflow.py WORKFLOW [--ci ci.yml]", file=sys.stderr)
            return 2
        ci = args[n + 1]
        del args[n : n + 2]
    if len(args) != 1:
        print("usage: check-release-workflow.py WORKFLOW [--ci ci.yml]", file=sys.stderr)
        return 2
    path = args[0]
    if ci is None:
        ci = os.path.join(os.path.dirname(os.path.abspath(path)), "ci.yml")
    try:
        with open(path, "rb") as f:
            data = f.read()
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError as e:
            raise YamlError(f"not UTF-8 (byte {e.start}: {e.reason})")
        doc = Parser(text).parse()
        fails = check(doc, ci)
    except YamlError as e:
        fails = [f"FAIL parse: {e}"]
    except OSError as e:
        print(f"check-release-workflow: {e}", file=sys.stderr)
        return 2
    for line in fails:
        print(line)
    if fails:
        return 1
    print(f"ok: {path} passes the release workflow rules")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
