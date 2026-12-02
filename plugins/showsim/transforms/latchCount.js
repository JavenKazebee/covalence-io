// Counts presses, for the server's tests: a plugin's transform, run in the
// core's sandbox as `io.covalence.test.showsim/latchCount` (dataflow spec §4.4).
export default defineTransform({
  id: "latchCount",
  version: 1,
  kind: "reducer",
  options: {},
  steps: { on: ["press"] },
  result: { type: "integer" },
  events: {},
  init: () => 0,
  step: (state, { event }) => {
    if (event === undefined) return undefined;
    return { state: state + 1, value: state + 1 };
  },
});
