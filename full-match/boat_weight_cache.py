"""Package and address exact native rollout weights on retained Boat workers."""
from base64 import b64encode
from gzip import compress
from hashlib import sha256
from pathlib import Path
import json
import os
import re
from shlex import join as shell_join
import subprocess
import tempfile
import tarfile
from dataclasses import dataclass
from threading import Lock

CAP = 122_000
PROTOCOL = "raw-weight-cache/v1"
WHITESPACE = re.compile(r"[ \t\r\n]*")


def digest(data):
    return sha256(data).hexdigest()


def split_residual(raw):
    """Return the exact UTF-8 prefix, value and suffix of the top-level property."""
    text = raw.decode("utf-8")
    decoder = json.JSONDecoder()
    cursor = WHITESPACE.match(text).end()
    if text[cursor:cursor + 1] != "{":
        raise ValueError("checkpoint must be a JSON object")
    cursor += 1
    keys = set()
    span = None
    while True:
        cursor = WHITESPACE.match(text, cursor).end()
        if not keys and text[cursor:cursor + 1] == "}":
            cursor += 1
            break
        key, cursor = decoder.raw_decode(text, cursor)
        if not isinstance(key, str) or key in keys:
            raise ValueError("checkpoint properties must be unique")
        keys.add(key)
        cursor = WHITESPACE.match(text, cursor).end()
        if text[cursor:cursor + 1] != ":":
            raise ValueError("missing checkpoint key separator")
        start = WHITESPACE.match(text, cursor + 1).end()
        value, cursor = decoder.raw_decode(text, start)
        if key == "optionResidual":
            if not isinstance(value, dict):
                raise ValueError("optionResidual must be an object")
            span = (start, cursor)
        cursor = WHITESPACE.match(text, cursor).end()
        separator = text[cursor:cursor + 1]
        cursor += 1
        if separator == "}":
            break
        if separator != ",":
            raise ValueError("invalid checkpoint property separator")
    if WHITESPACE.match(text, cursor).end() != len(text) or span is None:
        raise ValueError("missing optionResidual or trailing checkpoint data")
    start, end = span
    prefix, fragment, suffix = (part.encode("utf-8") for part in (text[:start], text[start:end], text[end:]))
    if prefix + fragment + suffix != raw:
        raise ValueError("checkpoint bytes cannot be reconstructed")
    return prefix, fragment, suffix


def cache_put(cache, data):
    key = digest(data)
    cache.mkdir(parents=True, exist_ok=True)
    path = cache / key
    with tempfile.NamedTemporaryFile(dir=cache, prefix=".incoming-") as handle:
        handle.write(data)
        handle.flush()
        try:
            os.link(handle.name, path)
        except FileExistsError:
            if path.read_bytes() != data:
                raise ValueError(f"cache integrity failure for {key}")
    return key


def prepare(checkpoint, sparring, opponent, cache):
    prefix, fragment, suffix = split_residual(checkpoint)
    envelope = {
        "protocol": PROTOCOL,
        "checkpoint": {"sha256": digest(checkpoint), "fragment": cache_put(cache, fragment),
                       "prefix": prefix.decode(), "suffix": suffix.decode()},
        "sparring": cache_put(cache, sparring),
        "opponent": cache_put(cache, opponent) if opponent is not None else None,
    }
    return envelope, {"checkpointBytes": len(checkpoint), "fragmentBytes": len(fragment),
                      "liveBytes": len(prefix) + len(suffix), "sparringBytes": len(sparring),
                      "opponentBytes": len(opponent or b"")}


def encode(envelope, env):
    raw = json.dumps(envelope, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    wire = "g" + b64encode(compress(raw, compresslevel=6, mtime=0)).decode("ascii")
    if len(wire) < CAP:
        return wire
    for quality in (6, 10):
        result = subprocess.run(["node", "-e", '''
const fs = require("node:fs"), z = require("node:zlib");
process.stdout.write(z.brotliCompressSync(fs.readFileSync(0), {
  params: {[z.constants.BROTLI_PARAM_QUALITY]: Number(process.argv[1])}
}));''', str(quality)], input=raw, check=True, capture_output=True, timeout=5, env=env)
        wire = "b" + b64encode(result.stdout).decode("ascii")
        if len(wire) < CAP:
            return wire
    return None


CACHE_DIRECTORY = ".pac-weight-cache-v1"
CACHE_REJECTED = "PAC_WEIGHT_CACHE_REJECTED_V1=1"
CACHE_READY = "PAC_WEIGHT_CACHE_READY_V1="
CACHE_INVENTORY = "PAC_WEIGHT_CACHE_INVENTORY_V1="
CACHE_SOURCE = Path(__file__).with_name("boat-weight-cache.cjs").read_text()
CACHE_NODE = CACHE_SOURCE + "\nmain(process.argv.slice(1));"
INSTALL_CACHE = r"""set -eu
archive=$1
cache=$2
node_source=$3
staged=$4
required=$5
mkdir -p "$cache"
scratch=$(mktemp -d "$cache/.pending.XXXXXX")
trap 'rm -rf -- "$scratch"; rm -f -- "$archive"' EXIT
tar -xzf "$archive" -C "$scratch"
node -e "$node_source" -- install "$cache" "$scratch" "$staged" "$required"
"""
CACHED_WEIGHTS = r"""set -eu
count=$1
destination=$2
cache=$3
node_source=$4
shift 4
if node -e "$node_source" -- unpack "$destination" "$cache" "$count" "$@"; then
  :
else
  printf '%s\n' 'PAC_WEIGHT_CACHE_REJECTED_V1=1'
  exit 74
fi
shift "$count"
if [ -n "${PAC_WAVE_RUNNER:-}" ]; then
  exec sh -c "$PAC_WAVE_RUNNER" train-wave "$@"
fi
exec sh train-wave.sh "$@"
"""


@dataclass(frozen=True)
class CachedWeights:
    chunks: tuple
    hashes: dict
    batch: "WeightCacheBatch"

    def command(self, destination, trainer):
        command = ["sh", "-c", CACHED_WEIGHTS, "unpack", str(len(self.chunks)),
                   destination, CACHE_DIRECTORY, CACHE_NODE, *self.chunks, *trainer]
        if len(shell_join(command).encode("utf-8")) < 125_000:
            return command


class WeightCacheBatch:
    def __init__(self, directory, env):
        self.directory = directory
        self.env = env
        self.keys = set()
        self.archive = directory.with_suffix(".tar.gz")
        self.archive_lock = Lock()

    def prepare(self, weights):
        try:
            policy = weights / "opponent.json"
            envelope, _ = prepare((weights / "checkpoint.json").read_bytes(),
                                  (weights / "sparring.json").read_bytes(),
                                  policy.read_bytes() if policy.is_file() else None, self.directory)
            wire = encode(envelope, self.env)
        except (OSError, ValueError, subprocess.SubprocessError):
            return None
        if wire is None:
            return None
        self.keys.update(key for key in (envelope["checkpoint"]["fragment"], envelope["sparring"], envelope["opponent"]) if key)
        return CachedWeights(tuple(wire[i:i + 32_000] for i in range(0, len(wire), 32_000)), {
            "checkpoint": envelope["checkpoint"]["sha256"],
            "sparring": envelope["sparring"], "opponent": envelope["opponent"],
        }, self)

    def seal(self):
        if self.keys:
            self.archive_for(self.keys)

    def subset(self, keys):
        keys = tuple(sorted(keys))
        if not keys or len(set(keys)) != len(keys) or not set(keys) <= self.keys:
            raise ValueError("Invalid weight cache object subset")
        return keys

    def archive_for(self, keys):
        keys = self.subset(keys)
        if len(keys) == len(self.keys):
            archive = self.archive
        else:
            fingerprint = digest(",".join(keys).encode("ascii"))
            archive = self.archive.with_name(self.directory.name + "-" + fingerprint + ".tar.gz")
        with self.archive_lock:
            if archive.is_file():
                return archive
            pending = None
            try:
                with tempfile.NamedTemporaryFile(dir=archive.parent, delete=False) as stream:
                    pending = Path(stream.name)
                    with tarfile.open(fileobj=stream, mode="w:gz", compresslevel=6) as bundle:
                        for key in keys:
                            path = self.directory / key
                            if digest(path.read_bytes()) != key:
                                raise ValueError(f"Local cache integrity failure for {key}")
                            bundle.add(path, arcname=key)
                pending.replace(archive)
                return archive
            except (OSError, ValueError, tarfile.TarError):
                return None
            finally:
                if pending is not None:
                    pending.unlink(missing_ok=True)

    def remote_check(self):
        return ["node", "-e", CACHE_NODE, "--", "check", CACHE_DIRECTORY, ",".join(sorted(self.keys))]

    def remote_inventory(self):
        return ["node", "-e", CACHE_NODE, "--", "inventory", CACHE_DIRECTORY, ",".join(sorted(self.keys))]

    def missing_objects(self, stdout):
        lines = [line[len(CACHE_INVENTORY):] for line in stdout.splitlines() if line.startswith(CACHE_INVENTORY)]
        if len(lines) != 1:
            raise ValueError("Missing or ambiguous weight cache inventory receipt")
        receipt = json.loads(lines[0])
        if not isinstance(receipt, dict) or set(receipt) != {"present", "missing"}:
            raise ValueError("Invalid weight cache inventory receipt")
        present, missing = receipt["present"], receipt["missing"]
        if (not isinstance(present, list) or not isinstance(missing, list)
                or not all(isinstance(key, str) for key in present + missing)
                or sorted(present + missing) != sorted(self.keys)
                or present != sorted(present) or missing != sorted(missing)):
            raise ValueError("Incomplete or inconsistent weight cache inventory")
        return tuple(missing)

    def remote_install(self, archive, keys=None):
        staged = sorted(self.keys) if keys is None else self.subset(keys)
        return ["sh", "-c", INSTALL_CACHE, "install", archive, CACHE_DIRECTORY,
                CACHE_NODE, ",".join(staged), ",".join(sorted(self.keys))]

    def attested(self, stdout):
        expected = "PAC_WEIGHT_CACHE_STAGED_V1=" + ",".join(sorted(self.keys))
        return expected in stdout.splitlines()
