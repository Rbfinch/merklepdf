"""Run a command in a terminal and answer it: terminal.py ANSWERS COMMAND...

ANSWERS is a JSON list of [text to wait for, answer]. ssh-keygen reads a passphrase
from the terminal and drops what was typed before it asked, so a pipe will not do.
"""
import json, os, pty, sys

answers, command = json.loads(sys.argv[1]), sys.argv[2:]
pid, terminal = pty.fork()
if pid == 0:
    os.execvp(command[0], command)
said, seen = b"", 0
while True:
    try:
        part = os.read(terminal, 65536)
    except OSError:  # Linux says so when the program has ended.
        part = b""
    if not part:
        break
    said += part
    while answers and answers[0][0].encode() in said[seen:]:
        text, answer = answers.pop(0)
        seen = said.index(text.encode(), seen) + len(text.encode())
        os.write(terminal, answer.encode() + b"\n")
sys.stdout.buffer.write(said.replace(b"\r\n", b"\n"))
sys.stdout.flush()
if answers:
    sys.exit(f"never asked: {answers[0][0]}")
sys.exit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))
