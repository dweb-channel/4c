#!/usr/bin/env python3
"""Offline Claude Code stream-json fixture. No account, socket or model call.

The text of a message picks the scenario. Everything received is logged beside
this file, which also holds the optional switches (`version`, `tools`, `broken`).
"""
import json
import os
import pathlib
import sys

HERE = pathlib.Path(sys.argv[0]).resolve().parent


def switch(name, default):
    file = HERE / name
    return file.read_text().strip() if file.exists() else default


if "--version" in sys.argv:
    print(switch("version", "2.1.265") + " (Claude Code)")
    sys.exit(0)


def log(value):
    with open(HERE / "wire.jsonl", "a") as file:
        file.write(json.dumps(value) + "\n")


log({"argv": sys.argv[1:], "nested": "CLAUDECODE" in os.environ, "cwd": os.getcwd()})
if switch("broken", ""):
    print("fixture cannot start", file=sys.stderr)
    sys.exit(1)


def option(name):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else None


SESSION = option("--resume") or option("--session-id")
TOOLS = switch("tools", "connected")
serial = 0


def emit(value):
    print(json.dumps(value), flush=True)


def init():
    emit({"type": "system", "subtype": "init", "session_id": SESSION,
          "mcp_servers": [{"name": "cccc", "status": TOOLS}]})


def named(uuid):
    return {"user_message_uuid": uuid, "user_message_uuids": [uuid]} if uuid else {}


def delta(text, uuid=None, parent=None):
    emit({"type": "stream_event", "parent_tool_use_id": parent, **named(uuid),
          "event": {"type": "content_block_delta", "index": 0,
                    "delta": {"type": "text_delta", "text": text}}})


def say(text, uuid=None, parent=None):
    global serial
    serial += 1
    message = f"msg-{serial}"
    emit({"type": "stream_event", "parent_tool_use_id": parent, "event": {"type": "ping"}})
    emit({"type": "stream_event", "parent_tool_use_id": parent, **named(uuid),
          "event": {"type": "message_start", "message": {"id": message}}})
    for piece in (text[:3], text[3:]):
        delta(piece, parent=parent)
    emit({"type": "assistant", "parent_tool_use_id": parent,
          "message": {"id": message, "content": [{"type": "text", "text": text}]}})


def result(uuid=None, **fields):
    emit({"type": "result", "subtype": "success", "is_error": False, "num_turns": 1,
          "result": "", **named(uuid), **fields})


def save():
    root = os.environ.get("CLAUDE_CONFIG_DIR")
    if root:
        folder = pathlib.Path(root) / "projects" / "fixture"
        folder.mkdir(parents=True, exist_ok=True)
        with open(folder / f"{SESSION}.jsonl", "a") as file:
            file.write("{}\n")


def background():
    init()
    say("background report")
    result(num_turns=0, origin={"kind": "task-notification"})
    result(origin={"kind": "task-notification"})


held = None
asked = None
for line in sys.stdin:
    record = json.loads(line)
    log(record)
    if record["type"] == "control_response":
        reply = record["response"].get("response", {})
        if asked:
            say(json.dumps(reply.get("updatedInput", {}).get("answers", reply["behavior"])), asked)
            result(asked)
            asked = None
        continue
    if record["type"] == "control_request":
        kind = record["request"]["subtype"]
        emit({"type": "control_response", "response": {
            "subtype": "success", "request_id": record["request_id"], "response": {}}})
        if kind == "interrupt" and held:
            if held != "queued":
                result(held, subtype="error_during_execution", is_error=True,
                       terminal_reason="aborted_streaming")
            held = None
        continue
    uuid = record["uuid"]
    text = record["message"]["content"]
    save()
    if text == "queued":
        held = "queued"
        continue
    if text == "during background work":
        # Claude is already answering something of its own when the input arrives.
        init()
        say("own work")
        say("yours", uuid)
        result(uuid)
        continue
    if text == "captured":
        # A real answer of Claude Code 2.1.358, cut to the fields that tell nothing about its user.
        for frame in (HERE / "captured.jsonl").read_text().splitlines():
            print(frame.replace("INPUT", uuid).replace("SESSION", SESSION), flush=True)
        continue
    init()
    if text == "hold":
        delta("working", uuid)
        held = uuid
    elif text == "subagent":
        emit({"type": "assistant", "parent_tool_use_id": None, **named(uuid), "message": {
            "id": "call", "content": [{"type": "tool_use", "id": "tool-1", "name": "Task",
                                       "input": {}}]}})
        say("subagent notes", parent="tool-1")
        emit({"type": "user", "parent_tool_use_id": None, "message": {"content": [
            {"type": "tool_result", "tool_use_id": "tool-1", "content": "done"}]}})
        say("the answer")
        result(uuid)
    elif text == "ask":
        delta("choose", uuid)
        asked = uuid
        emit({"type": "control_request", "request_id": "ask-1", "request": {
            "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": "tool-2",
            "input": {"questions": [{"question": "Which?", "multiSelect": False, "options": [
                {"label": "A"}, {"label": "B"}]}]}}})
    elif text == "limit":
        emit({"type": "rate_limit_event", "rate_limit_info": {
            "status": "rejected", "rateLimitType": "five_hour", "utilization": 1.0}})
        emit({"type": "assistant", "parent_tool_use_id": None, "error": "rate_limit",
              **named(uuid), "message": {"id": "limit", "content": [
                  {"type": "text", "text": "You've hit your limit"}]}})
        result(uuid, is_error=True)
    elif text == "crash":
        delta("half", uuid)
        sys.exit(3)
    else:
        say("hello there", uuid)
        result(uuid)
        if text == "then background":
            background()
log({"closed": True})
