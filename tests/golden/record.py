"""Record what the Python version does, as golden files.

Writes the scenarios (the input steps, also read by the Rust test ``tests/golden.rs``) and runs them
against the Python program. Only times, random IDs, process IDs, absolute paths and the intended
differences listed in DIFFERENCES.md are replaced.

    . .tools/env.sh && .tools/venv/bin/python tests/golden/record.py
"""

from __future__ import annotations

import json
import os
import re
import shlex
import shutil
import sqlite3
import stat
import subprocess
import sys
from datetime import UTC, datetime, timedelta
from pathlib import Path

GOLDEN = Path(__file__).resolve().parent
REPO = GOLDEN.parent.parent
VENV = REPO / ".tools" / "venv"
PROGRAM = [str(VENV / "bin" / "featuresmith")]
WORK = REPO / ".tools" / "golden-work"

PROJ = "<PROJECT>"


# -- scenario building -----------------------------------------------------


def write(path, content, mode=None):
    step = {"write": path, "content": content}
    if mode:
        step["mode"] = mode
    return step


def call(_server, tool, /, **args):
    return {"call": _server, "tool": tool, "args": args}


def cli(*args, stdin=None):
    step = {"cli": list(args)}
    if stdin is not None:
        step["stdin"] = stdin
    return step


def base_config(extra="", name="Example"):
    return (
        f"project_name: {name}\n"
        "tools:\n  playwright: false\n"
        "claude_executable: <ROOT>/bin/claude\n"
        "claude_projects_root: <ROOT>/claude/projects\n" + extra
    )


CONFIG = f"{PROJ}/.featuresmith/config.yml"


def project(config=None):
    return [{"git_init": PROJ}, write(CONFIG, config if config is not None else base_config())]


# -- render cases -------------------------------------------------------------

FULL = """\
project_name: Full Example
repo_root: code
project_instructions: [AGENTS.md, CLAUDE.md, docs/extra.md, missing.md]
product_doc: docs/product.md
runtime_guide: docs/runtime.md
design_authority: https://design.example.com/lab
reference_products: [Linear, "Height 2", 'it''s']
stage: {stage}
git:
  branch_prefix: feature/
  work_branch_prefix: wip/
  commit_name: Ada Lovelace
  commit_email: ada@example.com
auto_trust: false
commit_specs: true
tools:
  serena: true
  serena_url: http://127.0.0.1:9121/mcp
  playwright: true
mode: {mode}
models: {{implementation_engineer: opus, spec-writer: sonnet, lead: 'sonnet'}}
efforts: {{build: high, planner: max, scout: low}}
lead:
  autonomy: none
  usage_threshold: 90
context_window_tokens: 500000
"""

MINIMAL = """\
project_name: Minimal
stage: {stage}
mode: {mode}
commit_specs: false
tools:
  playwright: false
"""

ODD_NAME = "Zoë's \"Quoted\" App 🚀 \\ $HOME `x` 100% — 中文"
ODD = """\
project_name: "Zoë's \\"Quoted\\" App 🚀 \\\\ $HOME `x` 100% — 中文"
repo_root: "my code é"
project_instructions: ["AGENTS.md", "read me ü.md"]
product_doc: "docs/the product \\"v2\\".md"
runtime_guide: docs/runtime.md
design_authority: docs/lab é
reference_products: ["Nöt\\"ion"]
git:
  commit_name: "O'Brien \\"Bob\\" Ünsal"
  commit_email: "o'brien@exämple.com"
tools:
  playwright: false
"""


def docs_in(base):
    return [
        write(f"{base}/AGENTS.md", "rules\n"),
        write(f"{base}/CLAUDE.md", "rules\n"),
        write(f"{base}/docs/extra.md", "x\n"),
        write(f"{base}/docs/product.md", "x\n"),
        write(f"{base}/docs/runtime.md", "x\n"),
    ]


def render_cases():
    cases = {}

    def case(name, config, extra=(), proj="project"):
        cases[name] = {
            "project": proj,
            "steps": [{"git_init": PROJ}, write(CONFIG, config), *extra,
                      cli("render", "--project", PROJ), cli("render", "--project", PROJ),
                      cli("render", "--project", PROJ, "--check"), {"dump_tree": name}],
        }

    for stage in ("pre_production", "production"):
        short = "preprod" if stage == "pre_production" else "production"
        for mode in ("saver", "deep"):
            case(f"full-{mode}-{short}", FULL.format(stage=stage, mode=mode), docs_in(f"{PROJ}/code"))
            case(f"minimal-{mode}-{short}", MINIMAL.format(stage=stage, mode=mode))
    case(
        "odd-names",
        ODD,
        [
            write(f"{PROJ}/my code é/AGENTS.md", "a\n"),
            write(f"{PROJ}/my code é/read me ü.md", "a\n"),
            write(f"{PROJ}/my code é/docs/the product \"v2\".md", "a\n"),
            write(f"{PROJ}/my code é/docs/runtime.md", "a\n"),
            write(f"{PROJ}/my code é/docs/lab é/index.html", "a\n"),
        ],
        proj="pro ject's \"dir\" é",
    )
    # documents configured but missing: every document flag stays off
    case("missing-docs", "project_name: Gone\nproduct_doc: nope.md\nruntime_guide: nope2.md\n"
         "design_authority: nope3\ntools:\n  playwright: false\n  serena: false\n")
    # one document at a time
    case("only-runtime-guide", "project_name: R\nruntime_guide: docs/runtime.md\ntools:\n  playwright: true\n",
         [write(f"{PROJ}/docs/runtime.md", "x\n")])
    case("only-design-and-serena", "project_name: D\ndesign_authority: ui.md\ntools:\n  playwright: false\n"
         "  serena: yes\n  serena_url: \"http://h/é\"\n", [write(f"{PROJ}/ui.md", "x\n")])
    return cases


# -- tool scenarios -------------------------------------------------------------

SW = "specflows"


def spec_scenario():
    s = project()
    s += [{"list_tools": "spec"}]
    c = lambda tool, **a: call("spec", tool, **a)
    flow = "billing-flow"
    s += [
        c("create_specflow", specflow_id=flow, title="Billing — é", scope_body="Do it. Goal: ship. Scope: api only."),
        c("create_specflow", specflow_id=flow, title="Again", scope_body="x"),
        c("create_specflow", specflow_id="Bad_ID", title="x", scope_body="x"),
        c("create_specflow", specflow_id="a", title="", scope_body="x"),
        c("create_specflow", specflow_id="blank-title", title="   ", scope_body="x"),
        c("create_specflow", specflow_id="big", title="x", scope_body="y" * 51201),
        c("create_specflow", specflow_id="missing"),
        c("create_specflow", specflow_id="extra", title="t", scope_body="s", colour="red"),
        c("create_specflow", specflow_id=7, title=None, scope_body=["a"]),
        c("create_specflow", specflow_id="plain", title="Only", scope_body="No goal here"),
    ]
    base = dict(specflow_id=flow, task_id="T-1", task_name="  Name  ")
    scout = dict(base, source="req", lens="api", goal="g\nmore", scope="s")
    s += [
        c("create_scout_assignment", **scout),
        c("create_scout_assignment", **scout),
        c("create_scout_assignment", **dict(scout, round=2, non_goals="none of it", source_permissions="read only")),
        c("create_scout_assignment", **dict(scout, round=0)),
        c("create_scout_assignment", **dict(scout, round="3")),
        c("create_scout_assignment", **dict(scout, round=2.5)),
        c("create_scout_assignment", **dict(scout, round=True)),
        c("create_scout_assignment", **dict(scout, task_id="bad id")),
        c("create_scout_assignment", **dict(scout, goal=" ")),
        c("create_scout_assignment", **dict(scout, specflow_id="nope")),
        c("get_scout_assignment", specflow_id=flow, task_id="T-1"),
        c("get_scout_assignment", specflow_id=flow, task_id="T-1", round=1),
        c("get_scout_assignment", specflow_id=flow, task_id="T-1", round=9),
        c("get_scout_assignment", specflow_id=flow, task_id="T-1", round=-1),
        c("get_scout_assignment", specflow_id=flow, task_id="NONE"),
        c("get_research_assignment", specflow_id=flow, task_id="T-1"),
    ]
    research = dict(base, source="src", inputs="in", routing_decision="rd", research_questions="q?",
                    stopping_condition="stop", scope="sc")
    advisor = dict(base, mode="independent_decision", decision_question="dq", approved_outcome="ao",
                   user_approved_constraints="uac", options_visible="ov", claims_requiring_verification="crv",
                   changed_boundaries_requiring_closure="cb", primary_lens="security_authority", focus="f",
                   inputs="i", source="s", scope="sc")
    writer = dict(base, mode="single", source="s", inputs="i", goal="g", scope="sc")
    reviewer = dict(base, target="/abs/spec.md", lens="general", focus="f", inputs="i", source="s")
    s += [
        c("create_research_assignment", **research),
        c("create_research_assignment", **dict(research, round=2, non_goals="n", source_permissions="p")),
        c("get_research_assignment", specflow_id=flow, task_id="T-1", round=0),
        c("create_advisor_assignment", **advisor),
        c("create_advisor_assignment", **advisor),
        c("create_advisor_assignment", **dict(advisor, round=2, mode="reconciliation",
                                              primary_lens="cross_lens_reconciliation", non_goals="n")),
        c("create_advisor_assignment", **dict(advisor, round=3, mode="reconciliation")),
        c("create_advisor_assignment", **dict(advisor, round=3, primary_lens="cross_lens_reconciliation")),
        c("create_advisor_assignment", **dict(advisor, round=3, primary_lens="vibes")),
        c("create_advisor_assignment", **dict(advisor, round=3, mode="both")),
        c("get_advisor_assignment", specflow_id=flow, task_id="T-1"),
        c("create_spec_writer_assignment", **writer),
        c("create_spec_writer_assignment", **dict(writer, round=2, acceptance="AC-1", validation="v", non_goals="n")),
        c("create_spec_writer_assignment", **dict(writer, round=3, mode="master")),
        c("create_spec_writer_assignment", **dict(writer, round=5)),
        c("create_spec_writer_assignment", **dict(writer, task_id="M-1", mode="master")),
        c("create_spec_writer_assignment", **dict(writer, task_id="T-2", mode="both")),
        c("get_spec_writer_assignment", specflow_id=flow, task_id="T-1"),
        c("get_spec_writer_assignment", specflow_id=flow, task_id="T-1", round=1),
        c("create_spec_reviewer_assignment", **reviewer),
        c("create_spec_reviewer_assignment", **dict(reviewer, round=2, lens="product")),
        c("create_spec_reviewer_assignment", **dict(reviewer, round=3, lens="design_conformance")),
        c("create_spec_reviewer_assignment", **dict(reviewer, round=3, lens="mvp")),
        c("get_spec_reviewer_assignment", specflow_id=flow, task_id="T-1"),
        c("get_spec_reviewer_assignment", specflow_id=flow, task_id="T-1", round=1),
    ]
    s += [
        c("append_chat", specflow_id=flow, author="Spec", message="Hello — 😀\r\nsecond line\n\n---\n"),
        c("append_chat", specflow_id=flow, author="a\nb", message="m"),
        c("append_chat", specflow_id=flow, author="x" * 101, message="m"),
        c("append_chat", specflow_id=flow, author=" ", message="m"),
        c("append_chat", specflow_id=flow, author="A", message="  "),
        c("append_chat", specflow_id="nope", author="A", message="m"),
        c("count_chats", specflow_id=flow),
        c("count_chats", specflow_id="nope"),
        c("read_chats", specflow_id=flow),
        c("read_chats", specflow_id=flow, count=1),
        c("read_chats", specflow_id=flow, start=1, end=1),
        c("read_chats", specflow_id=flow, start=2, end=1),
        c("read_chats", specflow_id=flow, start=1),
        c("read_chats", specflow_id=flow, count=2, start=1, end=2),
        c("read_chats", specflow_id=flow, count=0),
        c("read_chats", specflow_id=flow, start="x", end=0),
        c("read_chats", specflow_id=flow, start=None, end=None, count="2"),
        c("read_assignment_log", specflow_id=flow, count=2),
        c("read_assignment_log", specflow_id=flow, start=1, end=2),
        c("append_assignment_log", specflow_id=flow, author="Assignment Reviewer", message="pass"),
        c("append_assignment_log", specflow_id=flow, author="", message="pass"),
        {"mkdir": f"{PROJ}/.featuresmith/state/spec/specflows/legacy"},
        write(f"{PROJ}/.featuresmith/state/spec/specflows/legacy/chat.md", "# Chat\r\n\r\n**Old - then**\r\n\r\nbody\r\n"),
        c("read_assignment_log", specflow_id="legacy"),
        c("read_chats", specflow_id="legacy"),
        c("append_assignment_log", specflow_id="legacy", author="Spec", message="lazy"),
        c("create_spec_writer_assignment", **dict(writer, specflow_id="legacy")),
        # a previous assignment that stored a state-relative output path
        write(f"{PROJ}/.featuresmith/state/spec/specflows/legacy/assignments/L-1/spec-writer-assignment-r1.md",
              "**Specflow ID:** legacy\n**Task ID:** L-1\n**Mode:** single\n"
              "**Spec Output Path:** `specflows/legacy/specs/old.md`\n"),
        c("create_spec_writer_assignment", **dict(writer, specflow_id="legacy", task_id="L-1", round=2)),
        c("get_spec_writer_assignment", specflow_id="legacy", task_id="L-1", round=1),
        write(f"{PROJ}/.featuresmith/state/spec/specflows/legacy/assignments/L-2/scout-assignment-r1.md",
              "**Specflow ID:** other\n**Task ID:** L-2\n"),
        c("get_scout_assignment", specflow_id="legacy", task_id="L-2"),
        {"symlink": f"{PROJ}/.featuresmith/state/spec/specflows/legacy/assignments/L-2/scout-assignment-r2.md",
         "target": "scout-assignment-r1.md"},
        c("get_scout_assignment", specflow_id="legacy", task_id="L-2"),
        {"symlink": f"{PROJ}/.featuresmith/state/spec/specflows/linked", "target": "../../.."},
        c("count_chats", specflow_id="linked"),
    ]
    ho = dict(specflow_id=flow, single_spec_path="/x/spec.md", task_id="T-1", task_name="N")
    s += [
        c("count_handoffs"),
        c("handoff_to_build", **ho),
        c("handoff_to_build", **dict(ho, master_spec_path="/x/master.md", supporting_files="- /x/a\n- /x/b\n")),
        c("handoff_to_build", **dict(ho, status="ready_for_ben")),
        c("handoff_to_build", **dict(ho, specflow_id="nope")),
        c("handoff_to_build", **dict(ho, task_name="password=hunter2")),
        c("handoff_to_build", **dict(ho, single_spec_path=" ")),
        c("read_handoffs"),
        c("read_handoffs", start=2, end=2),
        c("count_handoffs"),
    ]
    # registry and context
    slot = dict(orchestrator="spec", workflow_id=flow, task_id="T-1", role="spec-writer")
    s += [
        c("check_subagent_slot", **slot),
        c("register_subagent", **slot, agent_id="agentone"),
        c("check_subagent_slot", **slot),
        c("check_subagent_context", agent_id="agentone"),
        {"transcript": "warm", "records": [{"age": 90, "model": "claude-sonnet-5", "usage": {"input_tokens": 1000, "cache_creation": {"ephemeral_1h_input_tokens": 5}}}]},
        {"transcript": "stale", "records": [{"age": 4000, "usage": {"input_tokens": 10, "cache_creation": {"ephemeral_1h_input_tokens": 5}}}]},
        {"transcript": "five", "records": [{"age": 90, "usage": {"input_tokens": 10, "cache_creation": {"ephemeral_5m_input_tokens": 5}}}]},
        {"transcript": "full", "records": [{"age": 30, "usage": {"input_tokens": 150000, "cache_creation": {"ephemeral_1h_input_tokens": 1}}}]},
        {"transcript": "mid", "records": [{"age": 30, "usage": {"input_tokens": 70000, "cache_creation": {"ephemeral_1h_input_tokens": 1}}}]},
        {"transcript": "large", "records": [{"age": 30, "model": "claude-opus-5[1m]", "usage": {"input_tokens": 150000, "cache_creation": {"ephemeral_1h_input_tokens": 1}}}]},
        {"transcript": "packed", "records": [{"age": 30, "usage": {"input_tokens": 10}}], "compacted": True},
        {"transcript": "empty", "records": []},
        {"transcript": "warm2", "records": [{"age": 90, "usage": {"input_tokens": 1000, "cache_creation": {"ephemeral_1h_input_tokens": 5}}}]},
    ]
    for name in ("warm", "stale", "five", "full", "mid", "large", "packed", "empty", "nofile", "../x"):
        s.append(c("check_subagent_context", agent_id=name))
    s += [
        c("register_subagent", **slot, agent_id="warm"),
        c("check_subagent_slot", **slot),
        c("register_subagent", **slot, agent_id="mid"),
        c("check_subagent_slot", **slot),
        c("check_subagent_slot", **slot),
        c("register_subagent", **slot, agent_id="warm", nickname="  Ann  "),
        c("register_subagent", **slot, agent_id="warm2", nickname="Bo"),
        c("register_subagent", **slot, agent_id="stale", nickname="Cy"),
        c("check_subagent_slot", **slot, nickname="Ann"),
        c("check_subagent_slot", **slot, nickname="Cy"),
        c("check_subagent_slot", **slot, nickname="Zed"),
        c("check_subagent_slot", **slot),
        c("check_subagent_slot", **slot, nickname=None),
        c("register_subagent", **slot, agent_id="warm2", nickname="n\tb"),
        c("register_subagent", **slot, agent_id="warm2", nickname="n" * 101),
        c("register_subagent", **dict(slot, role="9x"), agent_id="warm"),
        c("register_subagent", **dict(slot, workflow_id="../x"), agent_id="warm"),
        c("register_subagent", **dict(slot, orchestrator="ben"), agent_id="warm"),
        c("register_subagent", **slot, agent_id="bad id"),
        c("register_subagent", **slot, agent_id=""),
        c("no_such_tool"),
        {"dump": "state"},
    ]
    return {"project": "project", "steps": s}


def design_scenario():
    s = project(base_config("design_authority: ui.md\ncontext_window_tokens: 2000\n"))
    s += [write(f"{PROJ}/ui.md", "x\n")]
    c = lambda tool, **a: call("spec", tool, **a)
    s += [
        c("create_specflow", specflow_id="screens", title="t", scope_body="s"),
        c("create_spec_reviewer_assignment", specflow_id="screens", task_id="T", task_name="n", target="t",
          lens="design_conformance", focus="f", inputs="i", source="s"),
        c("create_spec_reviewer_assignment", specflow_id="screens", task_id="T", task_name="n", target="t",
          lens="nope", focus="f", inputs="i", source="s", round=2),
        {"transcript": "small", "records": [{"age": 30, "usage": {"input_tokens": 1600, "cache_creation": {"ephemeral_1h_input_tokens": 1}}}]},
        c("check_subagent_context", agent_id="small"),
        {"dump": "state"},
    ]
    return {"project": "project", "steps": s}


SHA = "0123456789abcdef0123456789abcdef01234567"
HEADER = "| Requirement | Verdict | Evidence | Evidence type | Commit | Notes |\n|---|---|---|---|---|---|"


def summary(rows=None, sha_line=None, header=HEADER, heading="## Completion Claim Map"):
    rows = rows if rows is not None else f"| AC-1 — a \\| b | met | `x.py` | `repository` | `{SHA}` | n |"
    sha_line = sha_line if sha_line is not None else f"**Final accepted implementation commit:** `{SHA}`"
    return f"# Implementation Summary\n\n{sha_line}\n\n{heading}\n\n{header}\n{rows}\n\ntail\n"


def build_scenario():
    s = project()
    s += [{"list_tools": "build"}]
    c = lambda tool, **a: call("build", tool, **a)
    wid = "auth-review"
    wdir = f"{PROJ}/.featuresmith/state/build/workitems/{wid}"
    s += [
        c("create_build_workitem", workitem_id=wid, title="Auth Review", scope_body="Review. Goal: plan. Scope: orchestration only."),
        c("create_build_workitem", workitem_id=wid, title="Auth Review", scope_body="x"),
        c("create_build_workitem", workitem_id="Bad ID", title="t", scope_body="x"),
        c("create_build_workitem", workitem_id="x" * 122, title="t", scope_body="x"),
        c("create_build_workitem", workitem_id="secretive", title="t", scope_body="Authorization: Bearer abcdefgh12345678"),
        c("create_build_workitem", workitem_id="nosecret", title="t", scope_body="password=<redacted> token=*** \"secret\": \"<secret>\""),
        c("create_build_workitem", title="t"),
    ]
    plan = dict(workitem_id=wid, task_id="PLAN-001", task_name="Plan it", mode="simple", source="user",
                goal="Plan.", scope="Planning only.")
    good = f"{wdir}/plans/plan-001.md"
    s.append(c("create_build_planner_assignment", **plan))
    for bad in ("", f"{PROJ}/.featuresmith/state/build/workitems/other/plans/p.md", f"{wdir}/plans/../p.md",
                f"{wdir}/plans/p.txt", "/tmp/p.md", f"{wdir}/plans/", f"{wdir}/plans/.hidden.md"):
        s.append(c("create_build_planner_assignment", **plan, plan_output_path=bad))
    s += [
        c("create_build_planner_assignment", **dict(plan, mode="other"), plan_output_path=good),
        c("create_build_planner_assignment", **plan, plan_output_path=f"workitems/{wid}/plans/plan-001.md",
          non_goals="Do not implement.", validation="focused checks"),
        c("create_build_planner_assignment", **plan, plan_output_path=good),
        c("create_build_planner_assignment", **dict(plan, task_id="PLAN-002"), plan_output_path=f"`{wdir}/plans/UPPER.md`"),
        c("create_build_planner_assignment", **dict(plan, task_id="PLAN-003", goal="token = abc"), plan_output_path=good),
        {"mkdir": f"{wdir}/plans"},
        {"symlink": f"{wdir}/plans/link.md", "target": "/etc/hostname"},
        c("create_build_planner_assignment", **dict(plan, task_id="PLAN-004"), plan_output_path=f"{wdir}/plans/link.md"),
        c("append_build_chat", workitem_id=wid, author="planner",
          message=f"Type: planner_assignment\nAssignment: `{wdir}/assignments/PLAN-001/planner-assignment.md`"),
        c("append_build_chat", workitem_id=wid, author="planner", message="Type: planner_assignment\nno pointer"),
        c("append_build_chat", workitem_id=wid, author="planner", message="Type: planner_assignment\nAssignment: /tmp/x.md"),
        c("append_build_chat", workitem_id=wid, author="planner",
          message=f"Type: planner_assignment\nAssignment: {wdir}/assignments/PLAN-001/other.md"),
        c("append_build_chat", workitem_id=wid, author="planner",
          message=f"Type: planner_assignment\nAssignment: {wdir}/assignments/NONE/planner-assignment.md"),
        write(f"{wdir}/assignments/OLD/planner-assignment.md", "# old, no output path\n"),
        c("append_build_chat", workitem_id=wid, author="planner",
          message=f"Type: planner_assignment\nAssignment: workitems/{wid}/assignments/OLD/planner-assignment.md"),
        write(f"{wdir}/assignments/TWO/planner-assignment.md", "Plan Output Path: a.md\nPlan Output Path: b.md\n"),
        c("append_build_chat", workitem_id=wid, author="planner",
          message=f"Type: planner_assignment\nAssignment: {wdir}/assignments/TWO/planner-assignment.md"),
        write(f"{wdir}/assignments/BAD/planner-assignment.md", "**Plan Output Path:** /tmp/nope.md\n"),
        c("append_build_chat", workitem_id=wid, author="planner",
          message=f"Type: planner_assignment\nAssignment: {wdir}/assignments/BAD/planner-assignment.md"),
    ]
    eng = dict(workitem_id=wid, task_id="E-1", task_name="Eng", source="s", inputs="i", goal="g", scope="sc",
               validation="v")
    inv = dict(workitem_id=wid, task_id="I-1", task_name="Inv", source="s", symptom="sy", context="cx", scope="sc")
    s += [
        c("create_build_implementation_engineer_assignment", **eng),
        c("create_build_implementation_engineer_assignment", **eng),
        c("create_build_implementation_engineer_assignment", **dict(eng, round=2, non_goals="n")),
        c("create_build_implementation_engineer_assignment", **dict(eng, round=0)),
        c("create_build_implementation_engineer_assignment", **dict(eng, validation="")),
        c("create_build_investigator_assignment", **inv),
        c("create_build_investigator_assignment", **inv),
        c("create_build_investigator_assignment", **dict(inv, round=2, non_goals="n", diagnostics="d")),
        c("count_build_chats", workitem_id=wid),
        c("read_build_chats", workitem_id=wid, count=2),
        c("read_build_chats", workitem_id=wid, start=1, end=2),
        c("read_build_chats", workitem_id=wid, start=3, end=2),
        c("read_build_chats", workitem_id="nope"),
        c("count_build_chats", workitem_id="Bad ID"),
        c("append_build_chat", workitem_id=wid, author="planner", message="sk-abcdefghijklmnop"),
    ]
    ho = dict(workitem_id=wid, source_spec_path="/x/spec.md", task_id="T-1", task_name="Name")
    path = f"{wdir}/summaries/implementation-summary.md"
    s.append(c("handoff_build_to_spec", **ho, implementation_summary_path=path))
    variants = [
        summary(sha_line=""),
        summary(sha_line=f"**Final accepted implementation commit:** `{SHA}`\n**Final accepted implementation commit:** `{SHA}`"),
        summary(heading="## Claims"),
        summary(header="| Requirement | Verdict |\n|---|---|"),
        summary(header="| Requirement | Verdict | Evidence | Evidence type | Commit | Notes |\n|--|--|--|--|--|--|"),
        summary(rows=""),
        summary(rows="| a | met | e | t | x |"),
        summary(rows="| a | met | e | t | x | y | z |"),
        summary(rows="| a | met | e | t | x"),
        summary(rows=f"| | met | e | t | {SHA} | |"),
        summary(rows=f"| a | met | | t | {SHA} | |"),
        summary(rows=f"| a | met | e | | {SHA} | |"),
        summary(rows="| a | met | e | t | abc | |"),
        summary(rows=f"| a | failed | e | t | {SHA} | |"),
        summary(rows=f"| a | done | e | t | {SHA} | |"),
        summary(rows=f"| a | `Preserved` | e | t | {SHA} | |\n| b | deferred | e | t | `{SHA}` | |"),
        summary(),
    ]
    for text in variants:
        s += [write(path, text), c("handoff_build_to_spec", **ho, implementation_summary_path=path)]
    s += [
        c("handoff_build_to_spec", **ho, implementation_summary_path=f"  workitems/{wid}/summaries/implementation-summary.md ", status=" Complete "),
        c("handoff_build_to_spec", **ho, implementation_summary_path=path, status="done"),
        c("handoff_build_to_spec", **ho, implementation_summary_path=f"{wdir}/summaries/../summaries/implementation-summary.md"),
        c("handoff_build_to_spec", **dict(ho, workitem_id="nosecret"), implementation_summary_path=path),
        {"remove": path},
        {"symlink": path, "target": "/etc/hostname"},
        c("handoff_build_to_spec", **ho, implementation_summary_path=path),
        c("append_handoff", author="Build", message="hello"),
        c("append_handoff", author="Build", message="ghp_abcdefghijklmnopqrstuvwxyz"),
        c("count_handoffs"),
        c("read_handoffs", count=1),
        {"remove": f"{wdir}/chat.md"},
        c("count_build_chats", workitem_id=wid),
        {"symlink": f"{wdir}/chat.md", "target": "/etc/hostname"},
        c("append_build_chat", workitem_id=wid, author="a", message="m"),
        c("register_subagent", orchestrator="build", workflow_id=wid, task_id="E-1", role="implementation_engineer", agent_id="abc123"),
        {"dump": "state"},
    ]
    return {"project": "project", "steps": s}


def block(status, summary_text="Did it.", artifacts="none", extra=""):
    return f"Text.\n\n## Turn Status\nStatus: {status}\nSummary: {summary_text}\nArtifacts: {artifacts}\n{extra}"


DECISION = (
    "\n## Decision needed\nQ1: Which one?\nIt matters.\nOptions: A) this\nB) that\nRecommendation: A — cheap\n"
    "Kind: Product\n\nQ2: Keep it?\nOptions: A) yes B) no\nRecommendation: B\nKind: data\n"
)


def lead_scenario():
    s = project()
    s += [{"list_tools": "lead"}]
    c = lambda tool, **a: call("lead", tool, **a)
    iid = "new-thing"
    s += [
        c("create_lead_intent", intent_id=iid, title="New Thing", scope_body="Build it."),
        c("create_lead_intent", intent_id=iid, title="New Thing", scope_body="Build it."),
        c("create_lead_intent", intent_id="B", title="t", scope_body="s"),
        c("create_lead_intent", intent_id="leak", title="t", scope_body="xoxb-1234567890-abc"),
        c("handoff_lead_to_spec", intent_id=iid, intent_brief_path="/x/brief.md", task_id="T-1", task_name="N"),
        c("handoff_lead_to_spec", intent_id=iid, intent_brief_path="/x/brief.md", task_id="T-2", task_name="N", supporting_files="- /x/a"),
        c("handoff_lead_to_spec", intent_id=iid, intent_brief_path="/x/brief.md", task_id="T-2", task_name="N", status="ready"),
        c("handoff_lead_to_spec", intent_id="nope", intent_brief_path="/x", task_id="T", task_name="N"),
        c("append_lead_chat", intent_id=iid, author="Lead", message="note"),
        c("append_lead_chat", intent_id=iid, author="Lead", message="AKIAABCDEFGHIJKLMNOP"),
        c("count_lead_chats", intent_id=iid),
        c("read_lead_chats", intent_id=iid),
        c("read_lead_chats", intent_id=iid, start=2, end=3),
        c("count_lead_chats", intent_id="nope"),
        c("append_handoff", author="Lead", message="shared note"),
        c("read_handoffs"),
        c("count_handoffs"),
        c("list_sessions"),
        c("start_session", agent="spec", prompt="go", label="first"),
        cli("render", "--project", PROJ),
        c("start_session", agent="lead", prompt="go", label="x"),
        c("start_session", agent="spec", prompt="", label="x"),
        c("start_session", agent="spec", prompt="   ", label="x"),
        c("start_session", agent="spec", prompt="p", label="  "),
        c("start_session", agent="spec", prompt="p", label="l" * 101),
        c("start_session", agent="spec", prompt="p", label="l", priority=101),
        c("start_session", agent="spec", prompt="p" * 120001, label="l"),
        {"fake": [
            {"result": block("handed_off", "Spec ready.", "\n- /x/spec.md\n- `/x/other.md`")},
            {"result": block("needs_decision", extra=DECISION), "extra": [block("done", "Later result wins.")]},
            {"result": "```\n## Turn Status\n```\nStatus: done\n", "is_error": True},
            {"no_result": True, "stderr": "boom", "exit": 3},
            {"result": "## Turn Status\n```text\nStatus: blocked\nSummary: line one\nline two\n```\nignored\n" + DECISION},
            {"result": "no block at all"},
            {"sleep": 60, "result": "never"},
            {"result": "resumed fine\n\n## Turn Status\nStatus: nonsense\n"},
            {"result": "x", "init_session_id": "00000000-0000-0000-0000-000000000000"},
        ]},
        c("start_session", agent="spec", prompt="-brief with dash", label=" first "),
        cli("wait", "--project", PROJ, "--session", "<UUID1>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID1>"),
        c("resume_session", session_id="<UUID1>", message="answer"),
        cli("wait", "--project", PROJ, "--session", "<UUID1>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID1>"),
        c("start_session", agent="build", prompt="b1", label="second", priority=70),
        cli("wait", "--project", PROJ, "--session", "<UUID2>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID2>"),
        c("start_session", agent="build", prompt="b2", label="third", priority=0),
        cli("wait", "--project", PROJ, "--session", "<UUID3>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID3>"),
        c("start_session", agent="spec", prompt="b3", label="fourth"),
        cli("wait", "--project", PROJ, "--session", "<UUID4>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID4>"),
        c("start_session", agent="spec", prompt="b4", label="fifth"),
        cli("wait", "--project", PROJ, "--session", "<UUID5>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID5>"),
        c("start_session", agent="build", prompt="slow", label="sixth"),
        {"sleep": 0.5},
        c("read_session_result", session_id="<UUID6>"),
        c("resume_session", session_id="<UUID6>", message="now"),
        c("resume_session", session_id="<UUID6>", message="  "),
        cli("render", "--project", PROJ, "--if-idle"),
        cli("wait", "--project", PROJ, "--interval", "0.05", "--timeout", "0.2"),
        c("set_session_priority", session_id="<UUID6>", priority=90),
        c("pause_session", session_id="<UUID6>"),
        {"sleep": 0.5},
        c("read_session_result", session_id="<UUID6>"),
        c("pause_session", session_id="<UUID6>"),
        c("pause_session", session_id="<UUID1>"),
        c("resume_session", session_id="<UUID6>", message="continue"),
        cli("wait", "--project", PROJ, "--session", "<UUID6>", "--interval", "0.05"),
        c("read_session_result", session_id="<UUID6>"),
        c("set_session_priority", session_id="<UUID1>", priority=5),
        c("set_session_priority", session_id="<UUID1>", priority=-1),
        c("read_session_result", session_id="not-an-id"),
        c("read_session_result", session_id="11111111-1111-1111-1111-111111111111"),
        c("resume_session", session_id="11111111-1111-1111-1111-111111111111", message="m"),
        c("start_session", agent="spec", prompt="wrong id", label="seventh"),
        cli("wait", "--project", PROJ, "--session", "<UUID7>", "--interval", "0.05"),
        cli("wait", "--project", PROJ),
        cli("wait", "--project", PROJ, "--session", "nope"),
        c("list_sessions"),
        {"dump": "state"},
        {"dump": "claude"},
    ]
    return {"project": "project", "steps": s}


def trust_scenario():
    s = project(base_config("auto_trust: false\n"))
    c = lambda tool, **a: call("lead", tool, **a)
    claude_json = "<ROOT>/claude/.claude.json"
    s += [
        cli("render", "--project", PROJ),
        c("start_session", agent="spec", prompt="p", label="l"),
        write(claude_json, "{not json"),
        cli("trust", "--project", PROJ),
        c("start_session", agent="spec", prompt="p", label="l"),
        write(claude_json, "[1]"),
        cli("trust", "--project", PROJ),
        write(claude_json, '{"projects": []}'),
        cli("trust", "--project", PROJ),
        write(claude_json, '{"projects": {"<PROJECT>": 3}}'),
        cli("trust", "--project", PROJ),
        write(claude_json, '{"numStartups": 7, "name": "é \\u2028 \\u007f \\ud83d\\ude00", "f": 0.25, "projects": {"/other": {"history": [], "x": {}}, "<PROJECT>": {"allowedTools": []}}}', mode=0o640),
        cli("trust", "--project", PROJ),
        cli("trust", "--project", PROJ),
        {"dump": "claude"},
        {"remove": claude_json},
        cli("trust", "--project", PROJ),
        {"dump": "claude"},
        cli("trust", "--project", "<ROOT>/nowhere"),
        {"fake": [{"result": "ok"}]},
        c("start_session", agent="spec", prompt="p", label="l"),
        cli("wait", "--project", PROJ),
    ]
    return {"project": "project", "steps": s}


def event(agent_type="implementation-engineer", prompt="workitem_id: wi-1\nTask ID: T-1\n", agent_id="abc", tool="Agent"):
    return json.dumps({"tool_name": tool, "tool_input": {"subagent_type": agent_type, "prompt": prompt},
                       "tool_response": {"agentId": agent_id} if agent_id else {}})


def hook_scenario():
    s = project()
    h = lambda agent, stdin: cli("hook", "register-subagent", "--agent", agent, "--project", PROJ, stdin=stdin)
    s += [
        h("build", event()),
        h("build", event("Plan_Reviewer", "Workitem_ID : `wi-1`\n  task id: `T-2`\nNickname: Ann Lee  \n")),
        h("spec", event("general_advisor", "specflow id: f-1\nTask ID: T-1")),
        h("spec", event("spec-writer", "read /a/b/specflows/f-9/assignments/T-9/spec-writer-assignment-r1.md")),
        h("build", event("Explore")),
        h("build", event(tool="Bash")),
        h("lead", event()),
        h("build", event(agent_id="")),
        h("build", event(prompt="do it")),
        h("build", event(agent_id="bad id")),
        h("build", "not json"),
        h("build", "[1]"),
        h("build", json.dumps({"tool_name": "Agent", "tool_input": {}})),
        h("build", event("extra-role", agent_id="x1")),
        write(f"{PROJ}/.featuresmith/agents/build/roles.json", '{"extra-role": "Extra-Role"}'),
        h("build", event("extra-role", agent_id="x2")),
        {"dump": "state"},
    ]
    return {"project": "project", "steps": s}


def cli_scenario():
    s = [{"git_init": PROJ}]
    r = cli("render", "--project", PROJ)
    serve = cli("serve", "--agent", "lead", "--project", PROJ)
    s += [r, serve, cli("doctor", "--project", PROJ), cli("trust", "--project", PROJ),
          cli("wait", "--project", PROJ), cli("usage", "--project", PROJ),
          cli("watch-usage", "--project", PROJ)]
    bad = [
        "", "- a\n", "project_name: 3\n", "project_name: '  '\n", "project_name: x\nrepo_root: ''\n",
        "project_name: x\nstage: beta\n", "project_name: x\ngit: []\n", "project_name: x\ngit: {branch_prefix: ''}\n",
        "project_name: x\ngit: {commit_name: 1}\n", "project_name: x\ntools: {playwright: maybe}\n",
        "project_name: x\ntools: {serena: 1}\n", "project_name: x\nlead: {autonomy: all}\n",
        "project_name: x\nlead: {usage_threshold: 0}\n", "project_name: x\nlead: {usage_threshold: true}\n",
        "project_name: x\nmodels: {a: 1}\n", "project_name: x\nmode: fast\n", "project_name: x\nefforts: {a: huge}\n",
        "project_name: x\ncommit_specs: 'yes'\n", "project_name: x\nauto_trust: 1\n",
        "project_name: x\ncontext_window_tokens: 10\n", "project_name: x\nclaude_projects_root: 4\n",
        "project_name: x\nclaude_executable: ''\n", "project_name: x\nproject_instructions: a\n",
        "project_name: x\nreference_products: [1]\n", "project_name: x\nproduct_doc: ''\n",
    ]
    for text in bad:
        s += [write(CONFIG, text), r]
    s += [
        write(CONFIG, base_config("tools:\n  serena: true\n")), r,
        cli("doctor", "--project", PROJ),
        write(CONFIG, base_config("lead:\n  usage_threshold: 50\n")),
        cli("usage", "--project", PROJ),
        cli("watch-usage", "--project", PROJ, "--threshold", "0"),
        cli("watch-usage", "--project", PROJ, "--interval", "0.05"),
        cli("wait", "--project", PROJ),
        cli("doctor", "--project", PROJ),
        r,
        cli("doctor", "--project", PROJ),
        write(f"{PROJ}/.featuresmith/agents/lead/guidance/old/stale.md", "old"),
        write(f"{PROJ}/.featuresmith/agents/lead/.claude/settings.local.json", "{}"),
        write(f"{PROJ}/.featuresmith/agents/lead/CLAUDE.md", "edited"),
        cli("render", "--project", PROJ, "--check"),
        cli("doctor", "--project", PROJ),
        cli("render", "--project", PROJ, "--agent", "lead"),
        {"exists": f"{PROJ}/.featuresmith/agents/lead/.claude/settings.local.json"},
        {"exists": f"{PROJ}/.featuresmith/agents/lead/guidance/old"},
        write(CONFIG, base_config("unknown_thing: 1\nrepo_root: nowhere\nproduct_doc: gone.md\n"
                                  "claude_executable: <ROOT>/bin/claude\n")),
        cli("doctor", "--project", PROJ),
        write("<ROOT>/claude/.credentials.json", '{"claudeAiOauth": {"accessToken": "  "}}'),
        cli("usage", "--project", PROJ),
        write("<ROOT>/claude/.credentials.json", '{"claudeAiOauth": {"accessToken": "tok-secret-value"}}'),
        cli("doctor", "--project", PROJ),
        cli("version-does-not-exist"),
    ]
    return {"project": "project", "steps": s}


def scenarios():
    return {
        "spec": spec_scenario(),
        "design": design_scenario(),
        "build": build_scenario(),
        "lead": lead_scenario(),
        "trust": trust_scenario(),
        "hook": hook_scenario(),
        "cli": cli_scenario(),
    }


# -- YAML -------------------------------------------------------------------

YAML_SCALARS = [
    "", "~", "null", "Null", "NULL", "nul", "true", "True", "TRUE", "false", "yes", "Yes", "YES", "no", "No", "NO",
    "on", "On", "ON", "off", "Off", "OFF", "y", "n", "Y", "tRue", "0", "1", "-1", "+5", "010", "0o10", "0x1F", "0b101",
    "1_000", "08", "1:30", "190:20:30", "1.5", "-.5", ".5", "1.", "1e3", "1.0e+3", "1.0e3", ".inf", "-.Inf", ".NaN",
    "1,000", "2026-12-22", "2026-12-22T10:00:00Z", "<<", "=", "abc", "a b", "a: b", "- a", "[a, b]", "{a: 1}",
    "'it''s'", '"a\\tb"', '"\\u00e9 \\x41 \\U0001F600"', '"\\ud83d\\ude00"', "a # comment", "a#b", "'a # b'", "|\n  l1\n  l2",
    ">\n  l1\n  l2", "|-\n  x", "!!str 1", "!!int '7'", "&a x", "é 中 🚀", "http://x:1/y", "@x", "`x", "%x", "a\tb",
    "[", "{", "'x", '"x', "? a", "- - 1", "*missing", "a:\n- 1\nb:\n  c: [d, 'e', \"f\"]", "a: 1\na: 2",
    "a: &x [1]\nb: *x", "base: &b {a: 1, c: 3}\nm:\n  <<: *b\n  c: 2", "---\na: 1\n", "a: 1\n---\nb: 2\n",
    "a:\r\n  b: 1\r\n", "\ta: 1", "a: 1\n  b: 2", "key:    \nother: x", "1: a\ntrue: b\nnull: c", "a: >-\n  x\n\n  y\n",
]


def typed(value):
    if value is None:
        return None
    if isinstance(value, bool):
        return value
    if isinstance(value, int):
        return {"int": str(value)}
    if isinstance(value, float):
        return {"float": repr(value)}
    if isinstance(value, str):
        # PyYAML keeps the two halves of an escaped surrogate pair; a real string holds one character
        return value.encode("utf-16", "surrogatepass").decode("utf-16", "replace")
    if isinstance(value, list):
        return [typed(v) for v in value]
    if isinstance(value, dict):
        return {"map": [[typed(k), typed(v)] for k, v in value.items()]}
    return {"other": type(value).__name__}


def yaml_cases():
    import yaml

    documents = [f"k: {s}" if "\n" not in s else s for s in YAML_SCALARS] + YAML_SCALARS
    documents += [(REPO / "templates" / "config.example.yml").read_text(), (REPO / "templates" / "modes.yml").read_text()]
    cases = []
    for text in documents:
        try:
            cases.append({"yaml": text, "value": typed(yaml.safe_load(text))})
        except Exception:  # noqa: BLE001 - any failure to read is "error"
            cases.append({"yaml": text, "error": True})
    return cases


# -- the fake claude ------------------------------------------------------------

FAKE_CLAUDE = """\
#!/bin/sh
# A scripted stand-in for `claude`: turn N prints <root>/fake/N.jsonl.
root=$(cd "$(dirname "$0")/.." && pwd)
if [ "$1" = "--version" ]; then echo "9.9.9 (Claude Code)"; exit 0; fi
fake="$root/fake"
mkdir -p "$fake"
n=$(cat "$fake/counter" 2>/dev/null || echo 0)
echo $((n + 1)) > "$fake/counter"
sid=""
prev=""
for a in "$@"; do
    case "$prev" in --session-id|--resume) sid="$a" ;; esac
    prev="$a"
done
{
    for a in "$@"; do printf 'arg: %s\\n' "$a" | head -c 300; echo; done
    echo "cwd: $(pwd)"
    echo "bg_ceiling: $CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS"
    echo "stdin: $(head -c 10)"
} > "$fake/invocation-$n"
[ -f "$fake/$n.sleep" ] && exec sleep "$(cat "$fake/$n.sleep")"
[ -f "$fake/$n.jsonl" ] && sed "s/__SID__/$sid/g" "$fake/$n.jsonl"
[ -f "$fake/$n.stderr" ] && cat "$fake/$n.stderr" >&2
[ -f "$fake/$n.exit" ] && exit "$(cat "$fake/$n.exit")"
exit 0
"""


def fake_responses(root, responses):
    fake = root / "fake"
    shutil.rmtree(fake, ignore_errors=True)
    fake.mkdir()
    for n, response in enumerate(responses):
        def event_line(value):
            return json.dumps(value, separators=(",", ":")) + "\n"

        def result(text):
            is_error = bool(response.get("is_error"))
            return event_line({"type": "result", "subtype": "error_during_execution" if is_error else "success",
                               "is_error": is_error, "result": text, "session_id": "__SID__"})

        out = event_line({"type": "system", "subtype": "init",
                          "session_id": response.get("init_session_id", "__SID__")})
        if not response.get("no_result"):
            out += result(response.get("result", ""))
            for extra in response.get("extra", []):
                out += event_line({"type": "system", "subtype": "task_notification"}) + result(extra)
        (fake / f"{n}.jsonl").write_text(out)
        for key in ("sleep", "exit", "stderr"):
            if key in response:
                (fake / f"{n}.{key}").write_text(f"{response[key]}\n")


# -- running -----------------------------------------------------------------


class Server:
    def __init__(self, agent, project_dir, env, cwd):
        self.proc = subprocess.Popen(
            [*PROGRAM, "serve", "--agent", agent, "--project", str(project_dir)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            env=env, cwd=cwd, text=True, encoding="utf-8",
        )
        self.next_id = 0
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                    "clientInfo": {"name": "golden", "version": "1"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.proc.stdin.write(json.dumps(message) + "\n")
        self.proc.stdin.flush()

    def request(self, method, params):
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        while True:
            reply = json.loads(self.proc.stdout.readline())
            if reply.get("id") == self.next_id:
                return reply

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(timeout=20)


def iso_age(seconds):
    return (datetime.now(UTC) - timedelta(seconds=seconds)).isoformat().replace("+00:00", "Z")


class Run:
    def __init__(self, name, scenario):
        self.root = WORK / name / "r"
        shutil.rmtree(self.root.parent, ignore_errors=True)
        self.root.mkdir(parents=True)
        self.project = self.root / scenario["project"]
        self.project.mkdir()
        for sub in ("bin", "home", "claude", "fake"):
            (self.root / sub).mkdir()
        # uv and uvx are present, so that doctor's exit code is about the other checks only.
        for name in ("uv", "uvx"):
            stub = self.root / "bin" / name
            stub.write_text("#!/bin/sh\n")
            stub.chmod(0o755)
        fake = self.root / "bin" / "claude"
        fake.write_text(FAKE_CLAUDE)
        fake.chmod(0o755)
        self.env = {
            "PATH": f"{self.root}/bin:/usr/bin:/bin",
            "HOME": str(self.root / "home"),
            "CLAUDE_CONFIG_DIR": str(self.root / "claude"),
            "TZ": "UTC",
            "LANG": "C.UTF-8",
            "PYTHONDONTWRITEBYTECODE": "1",
        }
        self.uuids = []
        self.servers = {}
        self.log = []

    def expand(self, value):
        if isinstance(value, str):
            value = value.replace("<PROJECT>", str(self.project)).replace("<ROOT>", str(self.root))
            for n in range(len(self.uuids), 0, -1):
                value = value.replace(f"<UUID{n}>", self.uuids[n - 1])
            return value
        if isinstance(value, list):
            return [self.expand(v) for v in value]
        if isinstance(value, dict):
            return {k: self.expand(v) for k, v in value.items()}
        return value

    # normalizing

    def intended(self, text):
        """The intended differences: how the program is named and started."""
        server = str(REPO / "server")
        for uv in (str(self.root / "bin" / "uv"), "/home/abu/.local/bin/uv", "uv"):
            text = text.replace(f"{uv} run --quiet --project {shlex.quote(server)} featuresmith", "<FEATURESMITH>")
        text = re.sub(
            r'"command": "[^"]*uv",\n(\s*)"args": \[\n\s*"run",\n\s*"--quiet",\n\s*"--project",\n\s*"[^"]*",\n\s*"featuresmith",\n',
            r'"command": "<FEATURESMITH>",\n\1"args": [\n', text)
        text = text.replace("Run /featuresmith:init first.", "Run `featuresmith setup` first.")
        text = text.replace("run `featuresmith render` (or /featuresmith:init) to create", "run `featuresmith render` (or `featuresmith setup`) to create")
        text = text.replace("run `featuresmith render` (/featuresmith:init does this)", "run `featuresmith render` (`featuresmith setup` does this)")
        return text

    def normalize(self, text):
        text = self.intended(text)
        text = text.replace(str(self.root), "<ROOT>")
        for match in re.findall(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", text):
            if match not in self.uuids and not re.fullmatch(r"(.)\1{7}-\1{4}-\1{4}-\1{4}-\1{12}", match):
                self.uuids.append(match)
        for n, value in enumerate(self.uuids, 1):
            text = text.replace(value, f"<UUID{n}>")
        text = re.sub(r"\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d+)?)?(Z|[+-]\d\d:\d\d)", "<TIME>", text)
        text = re.sub(r'(\\?"(?:pid|pid_start_ticks|created_ns)\\?": ?)\d+', r"\1<N>", text)
        text = re.sub(r"\(pid \d+\)", "(pid <N>)", text)
        text = re.sub(r"Process \d+ ", "Process <N> ", text)
        return text

    def deep(self, value):
        if isinstance(value, str):
            return self.normalize(value)
        if isinstance(value, list):
            return [self.deep(v) for v in value]
        if isinstance(value, dict):
            return {k: ("<N>" if k in ("pid", "pid_start_ticks") and isinstance(v, int) else self.deep(v))
                    for k, v in value.items()}
        return value

    # steps

    def doctor_filter(self, out):
        keep = []
        for line in out.splitlines():
            if re.match(r"\[ *(ok|warn|FAIL)\] (python|uv|uvx|featuresmith)(:|$)", line):
                continue
            keep.append(re.sub(r"^\d+ problem\(s\)$", "<N> problem(s)", line))
        return "\n".join(keep) + "\n"

    def render_filter(self, out):
        """start and start.py are gone, and commands named by one word change prompt word counts."""
        out, written_scripts = re.subn(r"Wrote [^\n]*/\.featuresmith/start(\.py)?\n", "", out)

        def counts(m):
            # the two files belong to the lead agent; each was either written or unchanged
            return f"{int(m[1]) - written_scripts} written, {int(m[2]) - (2 - written_scripts)} unchanged"

        out = re.sub(r"^(\d+) written, (\d+) unchanged", counts, out, flags=re.M)
        out = re.sub(r"^OK (\d+) file", lambda m: f"OK {int(m[1]) - 2} file", out, flags=re.M)

        def words(match):
            # the lead's prompt names the command twice; it was six words and is now one
            if match[1] != "lead/lead":
                return match[0]
            return f"{match[1]}: {match[2]} parts, {int(match[3]) - 10} words"

        return re.sub(r"^(\S+): (\d+) parts, (\d+) words$", words, out, flags=re.M)

    def mode(self, path):
        return oct(stat.S_IMODE(path.lstat().st_mode))

    def dump_dir(self, base):
        files = {}
        for path in sorted(base.rglob("*")):
            rel = str(path.relative_to(base))
            if path.is_symlink():
                files[rel] = {"link": os.readlink(path)}
            elif path.is_dir():
                files[rel + "/"] = {}
            elif path.name == "registry.sqlite3":
                db = sqlite3.connect(path)
                rows = db.execute("SELECT * FROM subagent_slots ORDER BY id").fetchall()
                schema = [r[0] for r in db.execute("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")]
                files[rel] = {"rows": [list(r) for r in rows], "schema": [" ".join(s.split()) for s in schema],
                              "user_version": db.execute("PRAGMA user_version").fetchone()[0],
                              "journal": db.execute("PRAGMA journal_mode").fetchone()[0]}
                db.close()
            elif re.search(r"registry\.sqlite3-(wal|shm)$", path.name):
                continue
            else:
                files[rel] = {"mode": self.mode(path), "text": path.read_bytes().decode("utf-8", "replace")}
        return files

    def step(self, step):
        step = dict(step)
        if "write" in step:
            path = Path(self.expand(step["write"]))
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(self.expand(step["content"]).encode("utf-8"))
            if "mode" in step:
                path.chmod(step["mode"])
        elif "git_init" in step:
            subprocess.run(["git", "init", "-q", self.expand(step["git_init"])], check=True, env=self.env)
        elif "mkdir" in step:
            Path(self.expand(step["mkdir"])).mkdir(parents=True, exist_ok=True)
        elif "remove" in step:
            Path(self.expand(step["remove"])).unlink()
        elif "symlink" in step:
            path = Path(self.expand(step["symlink"]))
            path.parent.mkdir(parents=True, exist_ok=True)
            path.symlink_to(self.expand(step["target"]))
        elif "sleep" in step:
            import time

            time.sleep(step["sleep"])
        elif "fake" in step:
            fake_responses(self.root, step["fake"])
        elif "transcript" in step:
            path = self.root / "claude" / "projects" / "slug" / "session" / "subagents"
            path.mkdir(parents=True, exist_ok=True)
            lines = []
            for record in step["records"]:
                message = {"usage": record["usage"]}
                if "model" in record:
                    message["model"] = record["model"]
                lines.append(json.dumps({"type": "assistant", "timestamp": iso_age(record["age"]), "message": message}))
            if step.get("compacted"):
                lines.append(json.dumps({"type": "system", "subtype": "compact_boundary"}))
            lines.append("{partial")
            (path / f"agent-{step['transcript']}.jsonl").write_text("\n".join(lines) + "\n")
        elif "list_tools" in step:
            reply = self.server(step["list_tools"]).request("tools/list", {})
            tools = [{k: v for k, v in tool.items() if k != "_meta"} for tool in reply["result"]["tools"]]
            self.log.append({"list_tools": step["list_tools"], "tools": tools})
        elif "call" in step:
            params = {"name": step["tool"], "arguments": self.expand(step["args"])}
            reply = self.server(step["call"]).request("tools/call", params)
            result = reply.get("result", reply.get("error"))
            text = result["content"][0]["text"]
            # pydantic's link to its own documentation is not part of the behaviour
            text = re.sub(r"\n    For further information visit https://errors\.pydantic\.dev/\S+", "", text)
            entry = {"call": step["tool"], "isError": result.get("isError", False), "text": self.normalize(text)}
            if "structuredContent" in result:
                entry["structured"] = self.deep(result["structuredContent"])
            self.log.append(entry)
        elif "cli" in step:
            args = self.expand(step["cli"])
            done = subprocess.run(
                [*PROGRAM, *args], input=self.expand(step.get("stdin", "")), capture_output=True,
                text=True, env=self.env, cwd=self.root, timeout=120,
            )
            out, err = done.stdout, done.stderr
            if args[0] == "doctor":
                out = self.doctor_filter(out)
            if args[0] == "render":
                out = self.render_filter(out)
            if args[0].endswith("does-not-exist"):
                err = "<usage error>\n"
            self.log.append({"cli": " ".join(step["cli"]), "exit": done.returncode,
                             "stdout": self.normalize(out), "stderr": self.normalize(err)})
        elif "exists" in step:
            self.log.append({"exists": step["exists"], "value": Path(self.expand(step["exists"])).exists()})
        elif "dump" in step:
            if step["dump"] == "state":
                files = self.dump_dir(self.project / ".featuresmith" / "state")
                invocations = {p.name: p.read_text() for p in sorted((self.root / "fake").glob("invocation-*"))}
                if invocations:
                    files["<fake claude>"] = invocations
            else:
                files = {
                    p.name: {"mode": self.mode(p), "text": p.read_text()}
                    for p in sorted((self.root / "claude").glob(".claude.json*"))
                }
            # IDs name files, so learn them from the contents before the keys are rewritten
            self.normalize(json.dumps(files, ensure_ascii=False))
            self.log.append({"dump": step["dump"], "files": json.loads(
                self.normalize(json.dumps(files, ensure_ascii=False, sort_keys=True)))})
        elif "dump_tree" in step:
            base = self.project / ".featuresmith"
            out = []
            for path in sorted(base.rglob("*"), key=lambda p: str(p.relative_to(base))):
                rel = str(path.relative_to(base))
                if not path.is_file() or rel in ("config.yml", "start", "start.py"):
                    continue
                out.append(f"=================== {rel}\n{self.normalize(path.read_text())}")
            target = GOLDEN / "render" / f"{step['dump_tree']}.txt"
            target.parent.mkdir(exist_ok=True)
            target.write_text("".join(out))
        else:
            raise ValueError(step)

    def server(self, agent):
        if agent not in self.servers:
            self.servers[agent] = Server(agent, self.project, self.env, self.root)
        return self.servers[agent]

    def run(self, steps):
        for index, step in enumerate(steps):
            try:
                self.step(step)
            except Exception:
                print(f"step {index}: {str(step)[:300]}", file=sys.stderr)
                raise
        for server in self.servers.values():
            server.close()
        return self.log


def main():
    os.umask(0o022)
    (GOLDEN / "scenarios").mkdir(exist_ok=True)
    (GOLDEN / "transcripts").mkdir(exist_ok=True)
    every = {**scenarios(), **{f"render-{k}": v for k, v in render_cases().items()}}
    only = sys.argv[1:]
    if not only or "yaml" in only:
        cases = json.dumps(yaml_cases(), ensure_ascii=False, indent=1) + "\n"
        (GOLDEN / "yaml_cases.json").write_text(cases)
    for name, scenario in every.items():
        if only and name not in only:
            continue
        (GOLDEN / "scenarios" / f"{name}.json").write_text(json.dumps(scenario, ensure_ascii=False, indent=1) + "\n")
        log = Run(name, scenario).run(scenario["steps"])
        text = json.dumps(log, ensure_ascii=False, indent=2, sort_keys=True) + "\n"
        (GOLDEN / "transcripts" / f"{name}.json").write_text(text)
        print(name, len(log), "results")


if __name__ == "__main__":
    main()
