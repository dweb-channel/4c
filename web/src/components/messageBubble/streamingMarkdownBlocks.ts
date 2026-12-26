/**
 * 将流式 Markdown 按稳定块（段落、列表、表格、完整围栏代码块）切分：
 * - 正确追踪 ``` / ~~~ 围栏代码块，绝不在代码块内部按空行错误拆断；
 * - 前 N-1 块均为稳定块，交由 memo 缓存跳过重复解析与重渲；
 * - 仅最后 1 块作为活跃流式块随增量更新。
 */
export function splitMarkdownBlocks(markdown: string): string[] {
  const source = String(markdown || "");
  if (!source.trim()) return [];

  const lines = source.split(/\r?\n/);
  const blocks: string[] = [];
  let current: string[] = [];
  let fenceChar: "`" | "~" | null = null;
  let fenceLen = 0;

  const flush = () => {
    const joined = current.join("\n").trim();
    if (joined) blocks.push(joined);
    current = [];
  };

  for (const line of lines) {
    const fenceMatch = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (fenceMatch) {
      const marker = fenceMatch[1];
      const ch = marker[0] as "`" | "~";
      if (!fenceChar) {
        fenceChar = ch;
        fenceLen = marker.length;
      } else if (
        ch === fenceChar &&
        marker.length >= fenceLen &&
        /^ {0,3}(?:`{3,}|~{3,})\s*$/.test(line)
      ) {
        fenceChar = null;
        fenceLen = 0;
      }
      current.push(line);
      continue;
    }

    if (!fenceChar && line.trim() === "") {
      flush();
      continue;
    }

    current.push(line);
  }
  flush();
  return blocks;
}
