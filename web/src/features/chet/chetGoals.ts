/** A top-level list item of GOALS.md, with the lines Chet notes under it. */
export type ChetGoal = { line: number; text: string; done: boolean; notes: string[] };

const ITEM = /^[-*] (?:\[([ xX])\] ?)?(.*)$/;

export function parseGoals(text: string): ChetGoal[] {
  const goals: ChetGoal[] = [];
  let current: ChetGoal | null = null;
  text.split("\n").forEach((raw, line) => {
    const item = ITEM.exec(raw);
    if (item) {
      const goal = item[2].trim();
      current = goal ? { line, text: goal, done: /x/i.test(item[1] ?? ""), notes: [] } : null;
      if (current) goals.push(current);
    } else if (current && /^\s+\S/.test(raw)) {
      current.notes.push(raw.trim().replace(/^[-*] (?:\[[ xX]\] ?)?/, ""));
    } else if (raw.trim()) {
      current = null;
    }
  });
  return goals;
}

/** Null when the file no longer has this goal. */
export function setGoalDone(text: string, goal: ChetGoal, done: boolean): string | null {
  const goals = parseGoals(text).filter((item) => item.text === goal.text);
  const found = goals.find((item) => item.line === goal.line) ?? goals[0];
  if (!found) return null;
  const lines = text.split("\n");
  lines[found.line] = `- [${done ? "x" : " "}] ${found.text}`;
  return lines.join("\n");
}

export function addGoal(text: string, goal: string): string {
  const item = `- [ ] ${goal.trim().replace(/\s+/g, " ")}\n`;
  const body = text.trimEnd();
  if (!body) return item;
  // A list right under a paragraph would read as part of it.
  return `${body}\n${parseGoals(body).length ? "" : "\n"}${item}`;
}
