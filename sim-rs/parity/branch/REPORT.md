# Combat branch coverage

On the pinned upstream simulation, adding 62 targeted fights to the 4,148 recorded fights and 856 coverage fights increased covered arms from 9,187 to 9,276 of 10,972 (83.7% to 84.5%). Covered blocks increased from 5,970 to 6,035 of 7,284 (82.0% to 82.9%). The oracle traced 50,947 ticks in the additional fixtures. The Rust runner reproduced the oracle output byte for byte.

The remaining 1,696 arms include rare combat paths and paths outside the exercised fixtures. The aggregate percentage establishes the extent of the run. It cannot establish behavior on uncovered arms.

The retained cases include Terrain Pulse propagation, Column Crush at one and four stars, and a Swarm scenario. The generator also tried a five-hole Hyper Drill setup. It added no new arm to the baseline in this run. The selection manifest records the arms contributed by each retained case.
