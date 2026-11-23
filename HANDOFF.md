# Main goal handoff

The objective is to build a Pokémon Auto Chess engine that plays at 1500 ladder Elo. Use the native simulation and full action space. The main goal thread remains the source of truth for assigning waves, accepting promotions, and verifying strength.

## Starting point

- Wave 41 is the verified incumbent. Its checkpoint SHA-256 is `9a14f3f4f15dd552fc55154ba5a7862cf7c832dda39edfc6f3f19a90899a9552`.
- Wave 41 scored 53.21% over 512 mirrored games against Wave 35. The 95% interval was 51.29% to 55.15%.
- Active research at handoff covers paired-continuation targets, early credit assignment, and reusing native workers on Boat. Ask the main thread which run has finished and which experiment to execute next.
- Use Boat for parallel simulation. Receive an assignment and a reserved pool before starting work. Return complete artifacts and leave promotion to the main thread.
- Keep the 256 recorded human winning boards separate from training and checkpoint promotion. Final-board scores are a diagnostic. Report ladder Elo only when independently calibrated.

## Private run artifacts

Extract the supplied `pokemon-main-goal-handoff.tar.gz` archive into this checkout. It contains selected weights, hashes, scoped evaluation and research reports, and the Wave 30 learner board replay. The Wave 41 supplemental archive includes the promoted checkpoint and saved training history. The contents land under ignored `inputs/`. Supply any active Boat pool registry and credentials through the private Capy workspace.

See the [Boat runner](capy-boat-wave.sh) and the [practice and training documentation](PRACTICE-LAB.md).
