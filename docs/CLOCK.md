# Rational tempo clock v1

`morpheus schedule examples/tempo-clock.json` maps an authored tempo map and beat boundaries to an integer sample clock. The report retains the authored beat fractions and the exact residual for each rounding decision. This is the scheduling foundation for tracker rows and sample slices.

The input is a named-field JSON object up to 128 KiB. It has `version: 1`, `sample_rate` in 8,000–96,000 Hz, 1–128 `tempo` segments and 1–4,096 ordered `boundaries`. Every beat is an object with unsigned 32-bit `numerator` and strictly positive `denominator`. Each tempo segment has a `beat` and an integer `microseconds_per_beat` from 10,000 through 60,000,000. Segments start at zero and increase strictly. Multiple boundaries at one beat are valid.

Each tempo applies from its beat to the next segment. Integrate tempo from zero to each absolute boundary using reduced rational arithmetic. Round to nearest frame, with a positive exact half-frame rounded forward. Derive durations by subtracting adjacent rounded boundaries. Rounding each duration independently would accumulate error. A boundary's residual is the exact pre-rounding position minus the reported frame. The frame and residual fields are decimal strings for lossless transfer to JavaScript. Inputs that exhaust checked 128-bit rational arithmetic fail.

The example places beat 1/7 at frame 1714 with residual +2/7, then maps the two tempo changes to frames 9000 and 19080, and beat 2 to frame 22680. The Rust tests exercise fractional timing across two tempo changes, simultaneous frame positions, tie-breaking and malformed inputs. This command is independent of the source-bound project schema. A tracker, instrument bindings, playback and source slice provenance remain future consumers.
