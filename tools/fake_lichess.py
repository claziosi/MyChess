#!/usr/bin/env python3
"""A tiny fake Lichess server to try MyChess's Lichess mode without network.

    python3 tools/fake_lichess.py 8088
    MYCHESS_LICHESS_URL=http://127.0.0.1:8088 MYCHESS_LICHESS_AUTO=lip_test cargo run

Tokens: "lip_test" (normal account "Testeur"), "lip_bot" (BOT account).
It sends a challenge from Alice at once; accepting it, a seek or a challenge
to the AI starts a game where Alice answers each move from a short script,
offers a draw after three moves and resigns at the end of the script. It
also answers Lichess TV, game history, player cards, current game and the
OAuth flow (/oauth redirects straight back with a code).
"""

import json
import queue
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

LOCK = threading.Lock()
EVENTS = queue.Queue()
GAMES = {}  # id -> dict(moves=[...], queue=Queue, status, me_white)
REPLIES = ["e7e5", "b8c6", "g8f6", "f8c5", "d7d6", "c8g4"]


def account(token):
    if token == "lip_test":
        return {"id": "testeur", "username": "Testeur",
                "perfs": {"blitz": {"games": 12, "rating": 1720, "prov": False},
                          "rapid": {"games": 3, "rating": 1810, "prov": True}}}
    if token == "lip_bot":
        return {"id": "mychessbot", "username": "MyChessBot", "title": "BOT", "perfs": {}}
    return None


def challenge(cid="chal0001"):
    return {"id": cid, "url": "http://x/" + cid, "status": "created",
            "challenger": {"id": "alice", "name": "Alice", "rating": 1650, "online": True},
            "destUser": {"id": "testeur", "name": "Testeur", "rating": 1720},
            "variant": {"key": "standard", "name": "Standard"}, "rated": True,
            "speed": "blitz", "timeControl": {"type": "clock", "limit": 300, "increment": 3, "show": "5+3"},
            "color": "random", "direction": "in"}


def state(g):
    return {"type": "gameState", "moves": " ".join(g["moves"]), "wtime": g["wtime"],
            "btime": g["btime"], "winc": 3000, "binc": 3000, "status": g["status"],
            **({"winner": g["winner"]} if g.get("winner") else {}),
            **({"bdraw": True} if g.get("bdraw") else {})}


def start_game(gid, ai=False):
    with LOCK:
        GAMES[gid] = {"moves": [], "queue": queue.Queue(), "status": "started",
                      "wtime": 300000, "btime": 300000, "ai": ai}
    EVENTS.put({"type": "gameStart", "game": {
        "gameId": gid, "fullId": gid + "xxxx", "color": "white", "fen": "startpos",
        "isMyTurn": True, "speed": "blitz", "rated": not ai, "variant": {"key": "standard"},
        "opponent": {"id": "alice", "username": "Alice", "rating": 1650} if not ai else {"ai": 3}}})


def opponent_moves(gid):
    time.sleep(0.8)
    with LOCK:
        g = GAMES[gid]
        n = len(g["moves"]) // 2
        if g["status"] != "started":
            return
        if n < len(REPLIES):
            g["moves"].append(REPLIES[n])
            g["btime"] -= 2000
            if n == 2:
                g["bdraw"] = True
        else:
            g["status"] = "resign"
            g["winner"] = "white"
        g["queue"].put(state(g))


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        sys.stderr.write("fake-lichess: " + (fmt % args) + "\n")

    def token(self):
        a = self.headers.get("Authorization", "")
        return a[7:] if a.startswith("Bearer ") else None

    def send_json(self, obj, code=200):
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def start_stream(self):
        self.send_response(200)
        self.send_header("Content-Type", "application/x-ndjson")
        self.send_header("Connection", "close")
        self.end_headers()

    def line(self, obj):
        self.wfile.write((json.dumps(obj) + "\n").encode() if obj is not None else b"\n")
        self.wfile.flush()

    def form(self):
        n = int(self.headers.get("Content-Length") or 0)
        return {k: v[0] for k, v in parse_qs(self.rfile.read(n).decode()).items()}

    def do_GET(self):
        u = urlparse(self.path)
        p = u.path
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        if p == "/oauth":
            loc = f"{q['redirect_uri']}?code=fakecode&state={q['state']}"
            self.send_response(302)
            self.send_header("Location", loc)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if p == "/api/account":
            a = account(self.token())
            return self.send_json(a) if a else self.send_json({"error": "No such token"}, 401)
        if p == "/api/stream/event":
            if not account(self.token()):
                return self.send_json({"error": "No such token"}, 401)
            self.start_stream()
            self.line({"type": "challenge", "challenge": challenge()})
            try:
                while True:
                    try:
                        ev = EVENTS.get(timeout=3)
                        self.line(ev)
                    except queue.Empty:
                        self.line(None)
            except (BrokenPipeError, ConnectionResetError):
                return
        if p.startswith("/api/board/game/stream/") or p.startswith("/api/bot/game/stream/"):
            gid = p.rsplit("/", 1)[1]
            g = GAMES.get(gid)
            if not g:
                return self.send_json({"error": "Not found"}, 404)
            me = account(self.token())
            opp = {"aiLevel": 3} if g["ai"] else {"id": "alice", "name": "Alice", "rating": 1650}
            full = {"type": "gameFull", "id": gid, "rated": not g["ai"], "variant": {"key": "standard"},
                    "speed": "blitz", "clock": {"initial": 300000, "increment": 3000},
                    "white": {"id": me["id"], "name": me["username"], "rating": 1720},
                    "black": opp, "initialFen": "startpos", "state": state(g)}
            self.start_stream()
            try:
                self.line(full)
                if g["status"] != "started":
                    return
                self.line({"type": "chatLine", "room": "player", "username": "Alice", "text": "Bonne partie !"})
                while True:
                    try:
                        st = g["queue"].get(timeout=3)
                        self.line(st)
                        if st["status"] != "started":
                            return
                    except queue.Empty:
                        self.line(None)
            except (BrokenPipeError, ConnectionResetError):
                return
        if p.startswith("/api/stream/game/"):
            gid = p.rsplit("/", 1)[1]
            self.start_stream()
            moves = [("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR", "e2e4"),
                     ("rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR", "c7c5"),
                     ("rnbqkbnr/pp1ppppp/8/2p5/4P3/5N2/PPPP1PPP/RNBQKB1R", "g1f3")]
            try:
                self.line({"id": gid, "variant": {"key": "standard"}, "speed": "blitz", "rated": True,
                           "initialFen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                           "fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                           "player": "white", "turns": 0, "status": {"id": 20, "name": "started"},
                           "clock": {"initial": 180, "increment": 2},
                           "players": {"white": {"user": {"name": "Magnus", "title": "GM", "id": "magnus"}, "rating": 3100},
                                       "black": {"user": {"name": "Hikaru", "title": "GM", "id": "hikaru"}, "rating": 3050}}})
                for fen, lm in moves:
                    time.sleep(1.5)
                    self.line({"fen": fen, "lm": lm, "wc": 170, "bc": 175})
                while True:
                    time.sleep(3)
                    self.line(None)
            except (BrokenPipeError, ConnectionResetError):
                return
        if p.startswith("/game/export/"):
            return self.send_json({"id": p.rsplit("/", 1)[1], "moves": "", "status": "started"})
        if p == "/api/tv/channels":
            return self.send_json({
                "Bullet": {"user": {"name": "Magnus", "title": "GM", "id": "magnus"}, "rating": 3100, "gameId": "tvbullet", "color": "white"},
                "Blitz": {"user": {"name": "Hikaru", "title": "GM", "id": "hikaru"}, "rating": 3050, "gameId": "tvblitz", "color": "black"},
                "Rapid": {"user": {"name": "Alireza", "title": "GM", "id": "alireza"}, "rating": 2900, "gameId": "tvrapid", "color": "white"}})
        if p == "/api/account/playing":
            with LOCK:
                now = [{"gameId": gid, "color": "white", "isMyTurn": len(g["moves"]) % 2 == 0, "speed": "blitz",
                        "rated": True, "variant": {"key": "standard"}, "opponent": {"username": "Alice", "rating": 1650}}
                       for gid, g in GAMES.items() if g["status"] == "started"]
            return self.send_json({"nowPlaying": now})
        if p.startswith("/api/games/user/"):
            self.start_stream()
            games = [
                {"id": "h1", "rated": True, "variant": "standard", "speed": "blitz", "status": "mate", "winner": "white",
                 "createdAt": 1796860800000, "players": {"white": {"user": {"name": "Testeur", "id": "testeur"}, "rating": 1720},
                                                         "black": {"user": {"name": "Bob", "id": "bob"}, "rating": 1690}},
                 "moves": "e4 e5 Bc4 Nc6 Qh5 Nf6 Qxf7#", "clock": {"initial": 300, "increment": 3}},
                {"id": "h2", "rated": False, "variant": "standard", "speed": "rapid", "status": "resign", "winner": "black",
                 "createdAt": 1796774400000, "players": {"white": {"user": {"name": "Testeur", "id": "testeur"}, "rating": 1700},
                                                         "black": {"aiLevel": 5}},
                 "moves": "d4 d5 c4 e6 Nc3 Nf6", "clock": {"initial": 600, "increment": 5}},
                {"id": "h3", "rated": True, "variant": "standard", "speed": "blitz", "status": "draw",
                 "createdAt": 1796688000000, "players": {"white": {"user": {"name": "Carla", "id": "carla"}, "rating": 1750},
                                                         "black": {"user": {"name": "Testeur", "id": "testeur"}, "rating": 1710}},
                 "moves": "e4 c5 Nf3 d6", "clock": {"initial": 180, "increment": 2}},
            ]
            try:
                for g in games:
                    self.line(g)
            except (BrokenPipeError, ConnectionResetError):
                pass
            return
        if p.endswith("/current-game"):
            return self.send_json({"id": "tvblitz", "status": "started",
                                   "players": {"white": {"user": {"name": "Magnus", "id": "magnus"}},
                                               "black": {"user": {"name": "Hikaru", "id": "hikaru"}}}})
        if p.startswith("/api/user/"):
            name = p.rsplit("/", 1)[1]
            return self.send_json({"id": name.lower(), "username": name, "online": True, "createdAt": 1600000000000,
                                   "count": {"all": 120, "win": 60, "draw": 10, "loss": 50},
                                   "perfs": {"blitz": {"games": 100, "rating": 1720, "prov": False},
                                             "puzzle": {"games": 40, "rating": 1900}},
                                   "profile": {"location": "Paris", "bio": "Joueur de test"},
                                   "url": "https://lichess.org/@/" + name})
        if p == "/api/challenge":
            return self.send_json({"in": [challenge()], "out": []})
        self.send_json({"error": "Not found " + p}, 404)

    def do_POST(self):
        p = urlparse(self.path).path
        f = self.form()
        if p == "/api/token":
            ok = f.get("code") == "fakecode" and f.get("grant_type") == "authorization_code" and f.get("code_verifier")
            return self.send_json({"access_token": "lip_test", "expires_in": 31536000} if ok else {"error": "bad"},
                                  200 if ok else 400)
        if not account(self.token()):
            return self.send_json({"error": "No such token"}, 401)
        if p.endswith("/accept") and p.startswith("/api/challenge/"):
            EVENTS.put({"type": "challengeCanceled", "challenge": challenge()})
            start_game("game0001")
            return self.send_json({"ok": True})
        if p.endswith("/decline") or p.endswith("/cancel"):
            return self.send_json({"ok": True})
        if p == "/api/challenge/ai":
            gid = "aigame%02d" % len(GAMES)
            start_game(gid, ai=True)
            return self.send_json({"id": gid, "rated": False})
        if p.startswith("/api/challenge/"):
            dest = p.rsplit("/", 1)[1]
            c = challenge("out%04d" % len(GAMES))
            c["challenger"], c["destUser"] = c["destUser"], {"id": dest.lower(), "name": dest}
            return self.send_json(c)
        if p == "/api/board/seek":
            self.start_stream()
            try:
                for _ in range(2):
                    time.sleep(1)
                    self.line(None)
            except (BrokenPipeError, ConnectionResetError):
                return
            start_game("seek%04d" % len(GAMES))
            return
        if "/game/" in p:
            parts = p.split("/")
            gid = parts[4]
            g = GAMES.get(gid)
            if not g:
                return self.send_json({"error": "Not found"}, 404)
            action = parts[5]
            with LOCK:
                if action == "move":
                    g["moves"].append(parts[6])
                    g["wtime"] -= 1000
                    g.pop("bdraw", None)
                    g["queue"].put(state(g))
                    threading.Thread(target=opponent_moves, args=(gid,), daemon=True).start()
                elif action == "resign":
                    g["status"], g["winner"] = "resign", "black"
                    g["queue"].put(state(g))
                elif action == "abort":
                    g["status"] = "aborted"
                    g["queue"].put(state(g))
                elif action == "draw" and parts[6] == "yes" and g.get("bdraw"):
                    g["status"] = "draw"
                    g["queue"].put(state(g))
                elif action == "draw" and parts[6] == "no":
                    g.pop("bdraw", None)
                    g["queue"].put(state(g))
                elif action == "chat":
                    g["queue"].put({"type": "chatLine", "room": "player", "username": "Alice", "text": "Merci !"})
            return self.send_json({"ok": True})
        if p.startswith("/inbox/") or p == "/api/bot/account/upgrade":
            return self.send_json({"ok": True})
        self.send_json({"error": "Not found " + p}, 404)


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8088
    ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
