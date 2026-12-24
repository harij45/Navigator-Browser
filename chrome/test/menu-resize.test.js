const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

function createMenu(children, scrollTop = 0) {
  const source = fs.readFileSync('chrome/menu-popover.js', 'utf8');
  const start = source.indexOf('  let resizeFrame =');
  const end = source.indexOf('  const FALLBACK_EXT_SVG', start);
  assert.ok(start >= 0 && end > start);
  const frames = [];
  const calls = [];
  const shell = {
    children,
    scrollTop,
    getBoundingClientRect: () => ({ top: 20 }),
  };
  const context = vm.createContext({
    shell,
    requestAnimationFrame: callback => {
      frames.push(callback);
      return frames.length;
    },
    getComputedStyle: () => ({ paddingBottom: '5px' }),
    invoke: (command, args) => {
      calls.push({ command, height: args.height });
      return Promise.resolve();
    },
  });
  vm.runInContext(source.slice(start, end), context);
  return {
    schedule: force => vm.runInContext(`scheduleMenuResize(${Boolean(force)})`, context),
    flush: () => frames.splice(0).forEach(callback => callback()),
    calls,
    shell,
  };
}

function child(bottom, height, hidden = false) {
  return { hidden, getBoundingClientRect: () => ({ bottom, height }) };
}

test('menu height includes visible content and padding after scrolling', () => {
  const menu = createMenu([child(80, 30), child(900, 30, true), child(110, 30)], 10);
  menu.schedule();
  menu.flush();
  assert.deepEqual(menu.calls, [{ command: 'chrome_resize_menu_popover', height: 105 }]);
});

test('menu resize coalesces requests and can reapply after reopening', () => {
  const menu = createMenu([child(80, 30)]);
  menu.schedule();
  menu.schedule();
  menu.flush();
  menu.schedule();
  menu.flush();
  assert.equal(menu.calls.length, 1);
  menu.schedule(true);
  menu.flush();
  assert.equal(menu.calls.length, 2);
  menu.shell.children.push(child(115, 30));
  menu.schedule();
  menu.flush();
  assert.equal(menu.calls.at(-1).height, 100);
});
