"""Python client for the local full-game reinforcement-learning environment."""

import json
from urllib.error import HTTPError
from urllib.request import Request, urlopen


class FullMatch:
    """Reset and step one full match against the local or Codex-backed policies."""

    def __init__(self, base_url="http://127.0.0.1:47834", codex_opponents=False):
        self.base_url = base_url.rstrip("/")
        self.codex_opponents = codex_opponents
        self.session = None

    def _post(self, path, data):
        request = Request(
            f"{self.base_url}/training/{path}",
            data=json.dumps(data).encode(),
            headers={"Content-Type": "application/json"},
        )
        try:
            with urlopen(request, timeout=55) as response:
                return json.load(response)
        except HTTPError as error:
            detail = json.load(error).get("error", error.reason)
            raise RuntimeError(detail) from error

    def reset(self):
        self.close()
        self.session = self._post("reset", {"agents": self.codex_opponents})
        return self.session["observation"]

    def step(self, action):
        if self.session is None:
            raise RuntimeError("Reset before stepping the environment.")
        result = self._post(
            f"step/{self.session['roomId']}",
            {"key": self.session["key"], "action": action},
        )
        return (
            result["observation"],
            result["reward"],
            result["terminated"],
            {"hp_change": result["hpChange"]},
        )

    def close(self):
        if self.session is None:
            return
        session, self.session = self.session, None
        self._post(f"close/{session['roomId']}", {"key": session["key"]})

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
