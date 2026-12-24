#!/usr/bin/env python3
# What people keep in the drive, written through the mount until killed, and
# then checked: SQLite (journal and write-ahead log), git, an editor's save.
# Every acknowledged step is written to a log on the plain disk, flushed.
#   killwork.py write MODE ROOT LOG
#   killwork.py check MODE ROOT LOG
import os
import sqlite3
import subprocess
import sys

action, mode, root, log = sys.argv[1:5]


def acked():
    if not os.path.exists(log):
        return []
    return [int(x) for x in open(log).read().split()]


def ack(i):
    with open(log, 'a') as f:
        f.write(f'{i}\n')
        f.flush()
        os.fsync(f.fileno())


def git(*args):
    subprocess.run(['git', '-C', os.path.join(root, 'repo'), '-c', 'user.name=t', '-c', 'user.email=t@t.invalid', *args], check=True, stdout=subprocess.DEVNULL)


start = (acked() or [-1])[-1] + 1
if action == 'write':
    if mode.startswith('sqlite'):
        db = sqlite3.connect(os.path.join(root, 'app.sqlite'), isolation_level=None)
        db.execute('PRAGMA journal_mode=' + ('wal' if mode == 'sqlite-wal' else 'delete'))
        db.execute('PRAGMA synchronous=FULL')
        db.execute('CREATE TABLE IF NOT EXISTS t(id INTEGER PRIMARY KEY, body BLOB)')
        i = start
        while True:
            db.execute('BEGIN')
            db.execute('INSERT INTO t VALUES(?, ?)', (i, os.urandom(3000)))
            if i % 7 == 0:
                db.execute('UPDATE t SET body = ? WHERE id = ?', (os.urandom(5000), max(0, i - 3)))
            db.execute('COMMIT')
            ack(i)
            i += 1
    elif mode == 'git':
        repo = os.path.join(root, 'repo')
        os.makedirs(repo, exist_ok=True)
        if not os.path.exists(os.path.join(repo, '.git')):
            subprocess.run(['git', 'init', '-q', repo], check=True)
        # a git killed mid-step leaves its lock files, on any disk: git says
        # so and a person takes them away, as here
        for dirpath, _, names in os.walk(os.path.join(repo, '.git')):
            for n in names:
                if n.endswith('.lock'):
                    os.unlink(os.path.join(dirpath, n))
        i = start
        while True:
            with open(os.path.join(repo, f'f{i % 20}.txt'), 'w') as f:
                f.write(f'{i}\n' * 200)
            git('add', '-A')
            git('commit', '-q', '-m', f'c{i}')
            ack(i)
            i += 1
            if i % 10 == 0:
                git('gc', '-q')
    elif mode == 'editor':
        p = os.path.join(root, 'doc.txt')
        i = start
        while True:
            with open(p + '.swp', 'w') as f:
                f.write(f'version {i}\n' * 300)
                f.flush()
                os.fsync(f.fileno())
            os.rename(p + '.swp', p)
            ack(i)
            i += 1
else:
    done = acked()
    if mode.startswith('sqlite'):
        if not os.path.exists(os.path.join(root, 'app.sqlite')):
            sys.exit('the database is gone' if done else 0)
        db = sqlite3.connect(os.path.join(root, 'app.sqlite'))
        ok = db.execute('PRAGMA integrity_check').fetchone()[0]
        if ok != 'ok':
            sys.exit(f'integrity_check: {ok}')
        have = {r[0] for r in db.execute('SELECT id FROM t')} if done else set()
        lost = [i for i in done if i not in have]
        if lost:
            sys.exit(f'{len(lost)} committed transactions lost, first {lost[:5]}')
    elif mode == 'git':
        if not done:
            sys.exit(0)
        r = subprocess.run(['git', '-C', os.path.join(root, 'repo'), 'fsck', '--full'], capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit(f'git fsck: {r.stdout}{r.stderr}')
        msgs = subprocess.run(['git', '-C', os.path.join(root, 'repo'), 'log', '--format=%s'], capture_output=True, text=True, check=True).stdout.split()
        lost = [i for i in done if f'c{i}' not in msgs]
        if lost:
            sys.exit(f'{len(lost)} commits lost, first {lost[:5]}')
    elif mode == 'editor':
        if not done:
            sys.exit(0)
        text = open(os.path.join(root, 'doc.txt')).read()
        first = text.split('\n')[0]
        if not first.startswith('version ') or text != f'{first}\n' * 300 or int(first.split()[1]) < done[-1]:
            sys.exit(f'doc.txt not a whole saved version at or after {done[-1]}: {text[:40]!r}')
