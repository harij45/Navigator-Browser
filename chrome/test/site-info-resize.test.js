const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

function createSiteInfo(children, scrollTop = 0) {
  const source = fs.readFileSync('chrome/site-info-popover.js', 'utf8');
  const start = source.indexOf('  let resizeFrame =');
  const end = source.indexOf('  function renderPermissions', start);
  assert.ok(start >= 0 && end > start);
  const frames = [];
  const calls = [];
  const shell = {
    children,
    scrollTop,
    getBoundingClientRect: () => ({ top: 0 }),
  };
  const context = vm.createContext({
    shell,
    requestAnimationFrame: callback => {
      frames.push(callback);
      return frames.length;
    },
    getComputedStyle: () => ({ paddingBottom: '0px' }),
    invoke: (command, args) => {
      calls.push({ command, height: args.height });
      return Promise.resolve();
    },
  });
  vm.runInContext(source.slice(start, end), context);
  return {
    schedule: force => vm.runInContext(`scheduleSiteInfoResize(${Boolean(force)})`, context),
    flush: () => frames.splice(0).forEach(callback => callback()),
    calls,
    shell,
  };
}

function child(bottom, height, hidden = false) {
  return { hidden, getBoundingClientRect: () => ({ bottom, height }) };
}

test('site info popover sizes to visible sections and ignores hidden ones', () => {
  const pop = createSiteInfo([
    child(56, 56),
    child(126, 70),
    child(900, 140, true),
    child(452, 52),
  ]);
  pop.schedule();
  pop.flush();
  assert.deepEqual(pop.calls, [{ command: 'chrome_resize_site_info_popover', height: 452 }]);
});

test('site info popover shrinks and grows dynamically when sections change', () => {
  const pop = createSiteInfo([child(56, 56), child(480, 52)]);
  pop.schedule(true);
  pop.flush();
  assert.equal(pop.calls.at(-1).height, 480);

  pop.shell.children = [child(56, 56), child(192, 52)];
  pop.schedule(true);
  pop.flush();
  assert.equal(pop.calls.at(-1).height, 192);
});
