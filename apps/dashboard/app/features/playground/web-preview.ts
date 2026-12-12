export type PreviewableWebArtifact = {
  title: string;
  filename: string;
  rawHtml: string;
  srcDoc: string;
  kind: 'html' | 'svg';
  autoOpen: boolean;
};

export const SANDBOX_IFRAME_PERMISSIONS = 'allow-scripts';

export const PREVIEW_CONTENT_SECURITY_POLICY =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none';";

type FencedCodeBlock = {
  language: string;
  content: string;
};

const FENCED_BLOCK_PATTERN = /^([`~]{3,})([^\r\n]*)\r?\n([\s\S]*?)^\1[ \t]*$/gm;
const HTML_LANGUAGES = new Set(['html', 'htm', 'xhtml']);
const CSS_LANGUAGES = new Set(['css']);
const JS_LANGUAGES = new Set(['js', 'javascript', 'mjs']);
const SVG_LANGUAGES = new Set(['svg']);

function extractClosedFencedBlocks(markdown: string): FencedCodeBlock[] {
  const blocks: FencedCodeBlock[] = [];
  for (const match of markdown.matchAll(FENCED_BLOCK_PATTERN)) {
    const info = (match[2] ?? '').trim().toLowerCase();
    const language = info.split(/\s+/)[0] ?? '';
    const content = (match[3] ?? '').trim();
    if (!content) continue;
    blocks.push({ language, content });
  }
  return blocks;
}

function looksLikeFullHtmlDocument(code: string): boolean {
  return /<!doctype\s+html/i.test(code) || /<html[\s>]/i.test(code);
}

function looksLikeHtmlMarkup(code: string): boolean {
  return /<[a-zA-Z!][a-zA-Z0-9:-]*[\s/>]/.test(code);
}

function looksLikeSvgMarkup(code: string): boolean {
  return /<svg[\s>]/i.test(code);
}

function shouldAutoOpenHtmlPreview(
  primaryHtml: string,
  companionCss: string[],
  companionJs: string[],
): boolean {
  return (
    looksLikeFullHtmlDocument(primaryHtml) ||
    companionCss.length > 0 ||
    companionJs.length > 0 ||
    /<(?:style|script|canvas|svg|details|form|button|input)[\s>]/i.test(primaryHtml)
  );
}

function extractDocumentTitle(html: string): string | null {
  const match = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(html);
  const cleaned = match?.[1]?.replace(/\s+/g, ' ').trim() ?? '';
  return cleaned ? cleaned.slice(0, 64) : null;
}

function slugFilename(title: string, fallback: string, ext: string): string {
  const slug = title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40);
  return `${slug || fallback}.${ext}`;
}

function escapeCloseTag(code: string, tag: 'style' | 'script'): string {
  const pattern = new RegExp(`</${tag}`, 'gi');
  return code.replace(pattern, `<\\/${tag}`);
}

function stripLocalAssetRefs(html: string, hasCompanionCss: boolean, hasCompanionJs: boolean): string {
  let result = html;
  if (hasCompanionCss) {
    result = result.replace(
      /<link\b[^>]*rel=["']?stylesheet["']?[^>]*href=["'](?!https?:|data:|blob:)[^"']+["'][^>]*>/gi,
      '',
    );
  }
  if (hasCompanionJs) {
    result = result.replace(
      /<script\b[^>]*src=["'](?!https?:|data:|blob:)[^"']+["'][^>]*>\s*<\/script>/gi,
      '',
    );
  }
  return result;
}

function composeHtmlDocument(htmlBlock: string, companionCss: string[], companionJs: string[]): string {
  const cssCode = companionCss.join('\n\n').trim();
  const jsCode = companionJs.join('\n\n').trim();

  if (looksLikeFullHtmlDocument(htmlBlock)) {
    const needsCss = Boolean(cssCode) && !/<style[\s>]/i.test(htmlBlock);
    const needsJs = Boolean(jsCode) && !/<script(?:\s[^>]*)?>[\s\S]+?<\/script>/i.test(htmlBlock);
    let doc = stripLocalAssetRefs(htmlBlock, needsCss, needsJs);
    if (needsCss) {
      const styleTag = `<style>\n${escapeCloseTag(cssCode, 'style')}\n</style>`;
      if (/<\/head>/i.test(doc)) {
        doc = doc.replace(/<\/head>/i, `${styleTag}\n</head>`);
      } else if (/<body[\s>]/i.test(doc)) {
        doc = doc.replace(/<body([\s>])/i, `<head>${styleTag}</head>\n<body$1`);
      } else {
        doc = `${styleTag}\n${doc}`;
      }
    }
    if (needsJs) {
      const scriptTag = `<script>\n${escapeCloseTag(jsCode, 'script')}\n</script>`;
      if (/<\/body>/i.test(doc)) {
        doc = doc.replace(/<\/body>/i, `${scriptTag}\n</body>`);
      } else if (/<\/html>/i.test(doc)) {
        doc = doc.replace(/<\/html>/i, `${scriptTag}\n</html>`);
      } else {
        doc = `${doc}\n${scriptTag}`;
      }
    }
    return doc;
  }

  const baseStyles = [
    ':where(*, *::before, *::after) { box-sizing: border-box; }',
    ':where(html, body) { margin: 0; padding: 16px; background: #ffffff; color: #18181b; font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; line-height: 1.5; }',
  ].join('\n');

  return [
    '<!DOCTYPE html>',
    '<html lang="en">',
    '<head>',
    '  <meta charset="utf-8">',
    '  <meta name="viewport" content="width=device-width, initial-scale=1">',
    `  <style>\n${baseStyles}\n  </style>`,
    ...(cssCode ? [`  <style>\n${escapeCloseTag(cssCode, 'style')}\n  </style>`] : []),
    '</head>',
    '<body>',
    htmlBlock,
    ...(jsCode ? [`<script>\n${escapeCloseTag(jsCode, 'script')}\n</script>`] : []),
    '</body>',
    '</html>',
  ].join('\n');
}

function wrapSvgDocument(svg: string): string {
  return [
    '<!DOCTYPE html>',
    '<html lang="en">',
    '<head>',
    '  <meta charset="utf-8">',
    '  <meta name="viewport" content="width=device-width, initial-scale=1">',
    '  <style>',
    '    html, body { margin: 0; min-height: 100%; display: grid; place-items: center; padding: 16px; background: #ffffff; color: #18181b; }',
    '    svg { max-width: 100%; height: auto; }',
    '  </style>',
    '</head>',
    '<body>',
    svg,
    '</body>',
    '</html>',
  ].join('\n');
}

/**
 * Harden an HTML document for rendering inside an isolated `<iframe sandbox="allow-scripts">`.
 * Strips any author-provided CSP or meta-refresh overrides and injects a strict
 * zero-network Content-Security-Policy plus a low-specificity light canvas fallback.
 */
export function buildSandboxedPreviewDocument(rawHtml: string): string {
  const sanitized = rawHtml.replace(
    /<meta\b[^>]*http-equiv\s*=\s*(?:"(?:content-security-policy|refresh)"|'(?:content-security-policy|refresh)'|(?:content-security-policy|refresh))[^>]*>/gi,
    '',
  );

  const injectedHeadPrefix = [
    '<meta charset="utf-8">',
    `<meta http-equiv="Content-Security-Policy" content="${PREVIEW_CONTENT_SECURITY_POLICY}">`,
    '<style>:where(html,body){background:#ffffff;color:#18181b;}</style>',
  ].join('');

  if (/<head[\s>]/i.test(sanitized)) {
    return sanitized.replace(/<head([^>]*)>/i, `<head$1>${injectedHeadPrefix}`);
  }
  if (/<html[\s>]/i.test(sanitized)) {
    return sanitized.replace(/<html([^>]*)>/i, `<html$1><head>${injectedHeadPrefix}</head>`);
  }
  if (/<!doctype\s+html[^>]*>/i.test(sanitized)) {
    return sanitized.replace(/<!doctype\s+html[^>]*>/i, match => `${match}<head>${injectedHeadPrefix}</head>`);
  }
  return `<!DOCTYPE html><html><head>${injectedHeadPrefix}</head><body>${sanitized}</body></html>`;
}

export function extractPreviewableWebArtifact(
  markdown: string,
  fallbackTitle?: string,
): PreviewableWebArtifact | null {
  if (!markdown.trim()) return null;
  const blocks = extractClosedFencedBlocks(markdown);
  if (blocks.length === 0) return null;

  const htmlBlocks = blocks.filter(
    block =>
      (HTML_LANGUAGES.has(block.language) && looksLikeHtmlMarkup(block.content)) ||
      (block.language === '' && looksLikeFullHtmlDocument(block.content)),
  );

  if (htmlBlocks.length > 0) {
    const fullDocs = htmlBlocks.filter(block => looksLikeFullHtmlDocument(block.content));
    const candidates = fullDocs.length > 0 ? fullDocs : htmlBlocks;
    const primary = candidates.reduce((best, current) =>
      current.content.length > best.content.length ? current : best,
    );
    const companionCss = blocks.filter(block => CSS_LANGUAGES.has(block.language)).map(block => block.content);
    const companionJs = blocks.filter(block => JS_LANGUAGES.has(block.language)).map(block => block.content);
    const rawHtml = composeHtmlDocument(primary.content, companionCss, companionJs);
    const title = extractDocumentTitle(rawHtml) ?? fallbackTitle?.trim() ?? 'HTML preview';
    return {
      title,
      filename: slugFilename(title, 'preview', 'html'),
      rawHtml,
      srcDoc: buildSandboxedPreviewDocument(rawHtml),
      kind: 'html',
      autoOpen: shouldAutoOpenHtmlPreview(primary.content, companionCss, companionJs),
    };
  }

  const svgBlocks = blocks.filter(
    block =>
      (SVG_LANGUAGES.has(block.language) || block.language === 'xml') &&
      looksLikeSvgMarkup(block.content),
  );
  if (svgBlocks.length > 0) {
    const primary = svgBlocks.reduce((best, current) =>
      current.content.length > best.content.length ? current : best,
    );
    const rawHtml = wrapSvgDocument(primary.content);
    const title = fallbackTitle?.trim() || 'SVG preview';
    return {
      title,
      filename: slugFilename(title, 'preview', 'html'),
      rawHtml,
      srcDoc: buildSandboxedPreviewDocument(rawHtml),
      kind: 'svg',
      autoOpen: true,
    };
  }

  return null;
}

export function buildPreviewFromCodeBlock(
  language: string | undefined,
  code: string,
  fallbackTitle?: string,
): PreviewableWebArtifact | null {
  const normalized = (language ?? '').trim().toLowerCase();
  const trimmed = code.trim();
  if (!trimmed) return null;
  if (HTML_LANGUAGES.has(normalized) && looksLikeHtmlMarkup(trimmed)) {
    const rawHtml = composeHtmlDocument(trimmed, [], []);
    const title = extractDocumentTitle(rawHtml) ?? fallbackTitle?.trim() ?? 'HTML preview';
    return {
      title,
      filename: slugFilename(title, 'preview', 'html'),
      rawHtml,
      srcDoc: buildSandboxedPreviewDocument(rawHtml),
      kind: 'html',
      autoOpen: shouldAutoOpenHtmlPreview(trimmed, [], []),
    };
  }
  if ((SVG_LANGUAGES.has(normalized) || normalized === 'xml') && looksLikeSvgMarkup(trimmed)) {
    const rawHtml = wrapSvgDocument(trimmed);
    const title = fallbackTitle?.trim() || 'SVG preview';
    return {
      title,
      filename: slugFilename(title, 'preview', 'html'),
      rawHtml,
      srcDoc: buildSandboxedPreviewDocument(rawHtml),
      kind: 'svg',
      autoOpen: true,
    };
  }
  return null;
}
