// A reporter for vitest in CI: writes how many errors came from outside any test into the file OUTSIDE_ERRORS names.
// They fail a run, and vitest's JSON report doesn't have them: scripts/ci_again.py must not take such a run for one
// where only a test failed.
import { writeFileSync } from "node:fs";

export default class {
  onTestRunEnd(_modules, errors) {
    writeFileSync(process.env.OUTSIDE_ERRORS, JSON.stringify(errors.length));
  }
}
