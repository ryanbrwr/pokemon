"""Dispatch disjoint simulator shards over retained Boat workers."""

from collections import deque
from concurrent.futures import FIRST_COMPLETED, wait
import subprocess


def collect_boat_dynamic(pool, shard_count, slots, run, quarantined, *, physical_slot=lambda slot: slot):
    """Feed fixed shard indices through retained slots, in merge order."""
    idle = deque(slot for slot in slots if physical_slot(slot) not in quarantined)
    queue = deque(range(shard_count))
    in_flight = {}
    results = [None] * shard_count
    last_error = None
    while queue or in_flight:
        while queue and idle:
            slot = idle.popleft()
            if physical_slot(slot) in quarantined:
                continue
            index = queue.popleft()
            in_flight[pool.submit(run, index, slot)] = (index, slot)
        if not in_flight:
            raise RuntimeError(f"No healthy retained Boat workers for {len(queue)} remaining shards.") from last_error
        done, _ = wait(in_flight, return_when=FIRST_COMPLETED)
        for job in sorted(done, key=in_flight.__getitem__):
            index, slot = in_flight.pop(job)
            try:
                results[index] = job.result()
            except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
                # A lost connection can leave a remote job running. Never reuse that VM in this wave.
                quarantined.add(physical_slot(slot))
                last_error = error
                queue.appendleft(index)
            else:
                idle.append(slot)
    return results
