// Batch 4.1: the Multi view as it was before this batch. Fixtures, no runtime.
const h = require('../../e05-batch-02-1/tests/harness.cjs');
const { comms, fixtures } = require('../../e05-batch-03-1/tests/comms-harness.cjs');

(async () => {
  const browser = await h.chrome();
  const ui = await comms(browser, { scale: 1, state: fixtures() });
  await ui.start();
  await ui.page.getByRole('tab', { name: /Multi/ }).first().click();
  await h.sleep(1500);
  await ui.page.screenshot({ path: `${process.env.SHOTS}/01-before-1440.png` });
  await ui.context.close();
  await browser.close();
})();
