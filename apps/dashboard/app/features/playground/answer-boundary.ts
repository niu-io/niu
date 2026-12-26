const CLOSE_THINK_TAG = '</think>';
const OPEN_THINK_TAG = '<think>';

/**
 * Separate explicit protocol reasoning boundaries from the final answer without
 * regex-stripping arbitrary mid-response text or code examples:
 * - Case 1: Upstream already populated a separate `reasoning` / `reasoning_content`
 *   protocol field, and `content` starts with an isolated stray closing `</think>`
 *   boundary delimiter (preceded only by optional whitespace). Strip ONLY that
 *   leading protocol delimiter.
 * - Case 2: `reasoning` is empty and `content` begins with an explicit leading
 *   `<think>...</think>` protocol block. Extract that leading block into `reasoning`
 *   and return the remainder as `content`.
 * - All other occurrences (e.g., code blocks or explanations containing `</think>`)
 *   are preserved verbatim.
 */
export function splitReasoningAndAnswer(
  rawContent: string,
  rawReasoning?: string | null,
): { reasoning: string; content: string } {
  const existingReasoning = typeof rawReasoning === 'string' ? rawReasoning : '';
  const content = typeof rawContent === 'string' ? rawContent : '';

  if (existingReasoning.trim().length > 0) {
    const trimmedStart = content.trimStart();
    if (trimmedStart.startsWith(CLOSE_THINK_TAG)) {
      const afterTag = trimmedStart.slice(CLOSE_THINK_TAG.length).replace(/^\r?\n+/, '');
      return { reasoning: existingReasoning, content: afterTag };
    }
    return { reasoning: existingReasoning, content };
  }

  const trimmedStart = content.trimStart();
  if (trimmedStart.startsWith(OPEN_THINK_TAG)) {
    const closeIdx = trimmedStart.indexOf(CLOSE_THINK_TAG, OPEN_THINK_TAG.length);
    if (closeIdx !== -1) {
      const extracted = trimmedStart.slice(OPEN_THINK_TAG.length, closeIdx).trim();
      const remainder = trimmedStart.slice(closeIdx + CLOSE_THINK_TAG.length).replace(/^\r?\n+/, '');
      if (extracted.length > 0) {
        return { reasoning: extracted, content: remainder };
      }
    }
  }

  return { reasoning: existingReasoning, content };
}
