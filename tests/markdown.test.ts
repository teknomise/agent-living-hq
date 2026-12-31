import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { Markdown } from '../src/components/Markdown';

const html = (text: string) => renderToStaticMarkup(createElement(Markdown, { text }));

test('HTML written by an agent is text, never markup', () => {
  const out = html('<script>alert(1)</script>\n\n<img src=x onerror="alert(2)">\n\nplain <iframe src="//x.test"></iframe> text');
  assert.doesNotMatch(out, /<(script|img|iframe)\b/i);
  assert.match(out, /&lt;script&gt;/);
});

test('a link that would run something leads nowhere', () => {
  const out = html(
    [
      '[a](javascript:alert(1))',
      '[b](JaVaScRiPt:alert(1))',
      '[c](vbscript:msgbox)',
      '[d](data:text/html;base64,PHNjcmlwdD4=)',
      '[e](file:///etc/passwd)',
      '<javascript:alert(1)>',
      '![f](javascript:alert(1))',
    ].join('\n\n'),
  );
  assert.doesNotMatch(out, /href="\s*(javascript|vbscript|data|file):/i);
});

test('a picture is a link; nothing it names is fetched', () => {
  const out = html('![tracker](https://example.test/p.png)');
  assert.doesNotMatch(out, /<img\b/);
  assert.match(out, /href="https:\/\/example\.test\/p\.png"/);
});

test('links open apart from the page, without saying where they came from', () => {
  assert.match(html('[doc](https://example.test/a)'), /target="_blank" rel="noreferrer noopener"/);
});
