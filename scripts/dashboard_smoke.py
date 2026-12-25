"""Exercise dashboard decisions against the isolated Linux smoke-test workspace."""

import fcntl
import os
import pty
import re
import select
import sqlite3
import struct
import subprocess
import termios
import time


def check_dashboard(binary, env, database):
    master, slave = pty.openpty()

    def resize(cols, rows):
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))

    def attach():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    def frame(keys=b''):
        if keys:
            os.write(master, keys)
        output = bytearray()
        deadline = time.monotonic() + 8
        # Ratatui hides the cursor at the end of each dashboard frame.
        while b'\x1b[?25l' not in output:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([master], [], [], remaining)[0]:
                raise AssertionError(f'Dashboard did not redraw after {keys!r}: {output[-160:]}')
            output.extend(os.read(master, 65536))
        return re.sub(rb'\x1b\[[0-9;?]*[a-zA-Z]', b'', output)

    def records():
        with sqlite3.connect(database) as db:
            simulated = db.execute(
                "SELECT count(*) FROM audit_log WHERE event_kind='message_dry_run'"
            ).fetchone()[0]
            pending = db.execute(
                "SELECT count(*) FROM drafts WHERE status='pending_approval'"
            ).fetchone()[0]
            return simulated, pending

    resize(80, 24)
    original = termios.tcgetattr(slave)
    initial = records()
    assert initial[1] > 0
    process = subprocess.Popen(
        [binary, 'dashboard', '--faux'],
        env={**env, 'TERM': 'xterm-256color', 'NO_COLOR': '1'},
        stdin=slave, stdout=slave, stderr=slave, preexec_fn=attach,
    )
    try:
        frame()
        frame(b'3')
        frame(b'\x1b[200~xyay\x1b[201~')
        assert records() == initial
        assert b'Confirm' in frame(b'a')
        assert records() == initial
        frame(b'\x1b')
        frame(b'x')
        frame(b'n')
        assert records() == initial

        frame(b'a')
        resize(30, 10)
        assert b'Resize' in frame()
        frame(b'y')
        resize(80, 24)
        frame()
        frame(b'y')
        assert records() == initial

        frame(b'a')
        frame(b'y')
        assert records() == (initial[0] + 1, initial[1])
        os.write(master, b'q')
        assert process.wait(timeout=5) == 0
        assert termios.tcgetattr(slave) == original
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        os.close(master)
        os.close(slave)
    print('PASS dashboard paste, cancellation, resize, dry-run confirmation and terminal restore')
