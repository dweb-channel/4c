import { expect, it } from "vite-plus/test";
import { addGoal, parseGoals, setGoalDone } from "./chetGoals";

const FILE = "# Goals\n\nOne line per goal.\n\n- [ ] Ship 1.0\n  - beta is out\n- [x] Rest\n";

it("adds and checks off a goal without touching the rest of the file", () => {
  const [ship, rest] = parseGoals(FILE);
  expect(ship).toMatchObject({ text: "Ship 1.0", done: false, notes: ["beta is out"] });
  expect(rest).toMatchObject({ text: "Rest", done: true });
  expect(setGoalDone(FILE, ship, true)).toBe(FILE.replace("- [ ] Ship", "- [x] Ship"));
  expect(addGoal(FILE, " Learn\nRust ")).toBe(`${FILE}- [ ] Learn Rust\n`);
  // Chet moved the goal meanwhile, or removed it.
  expect(setGoalDone(`- [ ] New\n${FILE}`, ship, true)).toContain("- [x] Ship 1.0");
  expect(setGoalDone("# Goals\n", ship, true)).toBeNull();
});
