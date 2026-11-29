"""Store validated native evaluation results under exact shard identities."""

from hashlib import sha256
import json
from pathlib import Path
from tempfile import NamedTemporaryFile


def content_digest(value):
    return sha256(json.dumps(value, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def receipt_path(directory, identity):
    return directory / (content_digest(identity) + ".json")


def load_receipt(directory, identity):
    try:
        record = json.loads(receipt_path(directory, identity).read_bytes())
        result = record["result"]
        if (record.get("identity") == identity and isinstance(result, dict)
                and record.get("resultSha256") == content_digest(result)):
            return result
    except (OSError, ValueError, TypeError, KeyError):
        pass
    return None


def save_receipt(directory, identity, result):
    record = {"identity": identity, "resultSha256": content_digest(result), "result": result}
    path = None
    try:
        with NamedTemporaryFile(mode="w", dir=directory, delete=False) as temporary:
            path = Path(temporary.name)
            json.dump(record, temporary, separators=(",", ":"))
            temporary.write("\n")
        path.replace(receipt_path(directory, identity))
    finally:
        if path is not None:
            path.unlink(missing_ok=True)
