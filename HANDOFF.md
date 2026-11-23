# Main goal handoff

The objective is to build a Pokémon Auto Chess engine that plays at 1500 ladder Elo. Use the native simulation and full action space. The main goal thread remains the source of truth for assigning waves, accepting promotions, and verifying strength.

## Starting point

- Wave 35 is the verified incumbent at this snapshot. Its checkpoint SHA-256 is `fc02bf3ef5a37d7ae5c782687dc6b372ad169bce37e9534752a82cc767d80330`.
- Wave 40 scored 50.60% over 512 mirrored games against Wave 35. The 95% confidence interval was 48.71% to 52.54%. Keep Wave 35 until the main thread supplies a newer promoted incumbent.
- Active research at handoff covers paired-continuation targets, early credit assignment, and reusing native workers on Boat. Ask the main thread which run has finished and which experiment to execute next.
- Use Boat for parallel simulation. Receive an assignment and a reserved pool before starting work. Return complete artifacts and leave promotion to the main thread.
- Keep the 256 recorded human winning boards separate from training and checkpoint promotion. Final-board scores are a diagnostic. Report ladder Elo only when independently calibrated.

## Private run artifacts

Extract the supplied `pokemon-main-goal-handoff.tar.gz` archive into this checkout. It contains selected weights, hashes, scoped evaluation and research reports, and the Wave 30 learner board replay. The contents land under ignored `inputs/`. Supply any active Boat pool registry and credentials through the private Capy workspace.

See the [Boat runner](capy-boat-wave.sh) and the [practice and training documentation](PRACTICE-LAB.md).
