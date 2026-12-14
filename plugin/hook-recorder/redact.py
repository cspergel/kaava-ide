"""Redacts the H14 recorder's files before they are shared (kaava-native docs/user-guide-m7d.md,
H14): your home folder becomes C:/Users/user, and every prompt, message, result and tool input
text becomes made-up text of the same length. The JSON's keys, types and ids stay: they are what
settles M8's open details. Usage: python redact.py <the folder you recorded into> <an empty output folder>
"""
import json, os, re, sys

KEEP = {"hook_event_name", "session_id", "agent_id", "agent_type", "notification_type", "tool_name", "source", "reason", "permission_mode", "stop_hook_active", "tool_use_id", "agent_transcript_path", "transcript_path", "cwd"}
home = os.path.expanduser("~")

def scrub(v, key=None):
    if isinstance(v, dict):
        return {k: scrub(x, k) for k, x in v.items()}
    if isinstance(v, list):
        return [scrub(x, key) for x in v]
    if isinstance(v, str):
        s = v.replace(home, "C:\\Users\\user").replace(home.replace("\\", "/"), "C:/Users/user")
        return s if key in KEEP else re.sub(r"[^\s]", "x", s)
    return v

src, dst = sys.argv[1], sys.argv[2]
os.makedirs(dst, exist_ok=True)
for name in sorted(os.listdir(src)):
    p = os.path.join(src, name)
    if not name.endswith(".json"):
        continue
    raw = open(p, encoding="utf-8", errors="replace").read()
    try:
        out = json.dumps(scrub(json.loads(raw)), indent=1)
    except ValueError:
        out = json.dumps({"cut_or_unreadable": True, "bytes": len(raw)})
    open(os.path.join(dst, name), "w", encoding="utf-8").write(out)
print("redacted into", dst)
