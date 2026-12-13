const { readFileSync } = require('node:fs');
const { resolve } = require('node:path');
const vm = require('node:vm');

const root = resolve(__dirname, '../..');
const data = JSON.parse(readFileSync(resolve(root, 'docs/assets/data/setup.json'), 'utf8'));

function wizard(search = '') {
  const host = { dataset: {} };
  const context = {
    window: {}, URLSearchParams,
    location: { search, origin: 'https://stove.test', pathname: '/wizard/' },
    document: {
      readyState: 'complete',
      getElementById: () => host,
      querySelectorAll: () => [],
    },
  };
  vm.runInNewContext(readFileSync(resolve(root, 'docs/js/wizard.js'), 'utf8'), context);
  const app = context.window.wizardApp();
  app.data = data;
  app.loadFromUrl();
  return app;
}

module.exports = wizard;
