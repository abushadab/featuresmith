from __future__ import annotations

from .build.transport import (
    append_build_chat,
    count_build_chats,
    create_build_implementation_engineer_assignment,
    create_build_investigator_assignment,
    create_build_planner_assignment,
    create_build_workitem,
    handoff_build_to_spec,
    read_build_chats,
)
from .handoff_tools import append_handoff, count_handoffs, read_handoffs
from .spec.tools import SPEC_TOOL_FUNCTIONS, handoff_to_build
from .registry_tools import check_subagent_context, check_subagent_slot, register_subagent
from .session_tools import (
    list_sessions,
    pause_session,
    read_session_result,
    resume_session,
    set_session_priority,
    start_session,
)
from .lead.transport import (
    append_lead_chat,
    count_lead_chats,
    create_lead_intent,
    handoff_lead_to_spec,
    read_lead_chats,
)

AGENTS = ("lead", "spec", "build")

BUILD_BASE_TOOL_FUNCTIONS = [
    create_build_workitem,
    create_build_planner_assignment,
    create_build_implementation_engineer_assignment,
    create_build_investigator_assignment,
    handoff_build_to_spec,
    append_build_chat,
    count_build_chats,
    read_build_chats,
]

HANDOFF_TOOL_FUNCTIONS = [
    append_handoff,
    count_handoffs,
    read_handoffs,
]

# The spec agent reads the shared handoff thread but posts only through handoff_to_build.
SPEC_HANDOFF_TOOL_FUNCTIONS = [
    count_handoffs,
    read_handoffs,
]

GLOBAL_TOOL_FUNCTIONS = [
    register_subagent,
    check_subagent_slot,
    check_subagent_context,
]

SESSION_TOOL_FUNCTIONS = [
    start_session,
    resume_session,
    list_sessions,
    read_session_result,
    set_session_priority,
    pause_session,
]

SESSION_TOOL_FUNCTIONS = [
    start_session,
    resume_session,
    list_sessions,
    read_session_result,
    set_session_priority,
    pause_session,
]

LEAD_BASE_TOOL_FUNCTIONS = [
    create_lead_intent,
    handoff_lead_to_spec,
    append_lead_chat,
    count_lead_chats,
    read_lead_chats,
] + SESSION_TOOL_FUNCTIONS

TOOLSETS = {
    "build": BUILD_BASE_TOOL_FUNCTIONS + HANDOFF_TOOL_FUNCTIONS + GLOBAL_TOOL_FUNCTIONS,
    "lead": LEAD_BASE_TOOL_FUNCTIONS + HANDOFF_TOOL_FUNCTIONS + GLOBAL_TOOL_FUNCTIONS,
    "spec": (SPEC_TOOL_FUNCTIONS + SPEC_HANDOFF_TOOL_FUNCTIONS + [handoff_to_build] + GLOBAL_TOOL_FUNCTIONS),
}


def register_tools(mcp, agent: str) -> None:
    try:
        tool_functions = TOOLSETS[agent]
    except KeyError as exc:
        raise ValueError(f"Unknown agent {agent!r}; expected one of: {', '.join(AGENTS)}") from exc

    for tool_func in tool_functions:
        mcp.tool()(tool_func)
