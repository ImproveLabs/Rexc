// What one runtime may not pile up: names a file expects, the memory of a large string, calls its host won't run.
(function () {
  const { Life, Check } = expo.modules;
  const failed = [];
  function check(ok, label) { if (!ok) failed.push(label); }

  for (let i = 0; i < 100; i++) Life.__rexcExpect({ Item: ['value', 'add'] });
  check(expected('Item') === 2, 'expected members pile up: ' + expected('Item'));

  for (const letter of ['a', 'é']) {
    check(Check.text(letter.repeat(1e6)).length === 1e6, 'large text');
    check(Check.text(letter) === letter, 'small text');
  }
  check(scratch() <= 64 * 1024, 'a large string is kept: ' + scratch());

  discard();
  for (let i = 0; i < 1000; i++) Life.send(() => {}, i);
  check(queued() === 0, 'calls nobody will run pile up: ' + queued());
  if (failed.length) throw Error(failed.join('; '));
  log('nothing piles up');
})();
