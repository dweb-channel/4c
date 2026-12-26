import { memo, useMemo } from "react";

import { classNames } from "../../utils/classNames";
import { LazyMarkdownRenderer } from "../LazyMarkdownRenderer";
import { splitMarkdownBlocks } from "./streamingMarkdownBlocks";

const HIGH_THROUGHPUT_CHAR_LIMIT = 4000;

const CachedMarkdownBlock = memo(function CachedMarkdownBlock({
  content,
  isDark,
  animateEnter,
}: {
  content: string;
  isDark: boolean;
  animateEnter: boolean;
}) {
  return (
    <div
      data-stream-md-block
      className={classNames(animateEnter && "workbench-stream-block-enter")}
    >
      <LazyMarkdownRenderer
        content={content}
        isDark={isDark}
        className="max-w-full"
        fallback={
          <div className="max-w-full break-words whitespace-pre-wrap text-[var(--color-text-primary)]">
            {content}
          </div>
        }
      />
    </div>
  );
});

/**
 * 轻量流式 Markdown 正文渲染器：
 * - 按稳定块拆分并用 React.memo 缓存前序稳定段落，只增量重渲末尾活跃段落；
 * - 新抵达段落施加极轻柔的 140ms 淡入（高吞吐 >4000 字符或 prefers-reduced-motion 自动降级）；
 * - 零额外外边距，确保与落盘 MessageBubble 像素级 0px 垂直对齐且不干扰文字复制选区。
 */
export const StreamingMarkdownBody = memo(function StreamingMarkdownBody({
  content,
  isDark,
}: {
  content: string;
  isDark: boolean;
}) {
  const blocks = useMemo(() => splitMarkdownBlocks(content), [content]);
  if (blocks.length === 0) return null;

  const allowEnterFade = content.length <= HIGH_THROUGHPUT_CHAR_LIMIT;

  if (blocks.length === 1) {
    return (
      <div data-streaming-markdown-body>
        <CachedMarkdownBlock content={blocks[0]} isDark={isDark} animateEnter={allowEnterFade} />
      </div>
    );
  }

  return (
    <div data-streaming-markdown-body>
      {blocks.map((block, index) => (
        <CachedMarkdownBlock
          key={index}
          content={block}
          isDark={isDark}
          animateEnter={allowEnterFade && index > 0}
        />
      ))}
    </div>
  );
});
