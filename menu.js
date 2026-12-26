// Where the links don't fit beside the name, a button opens them all at once.
(() => {
  const bar = document.querySelector('.bar'), nav = bar.querySelector('nav');
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'menu';
  button.textContent = document.documentElement.lang === 'el' ? 'Μενού' : 'Menu';
  nav.id = 'menu';
  button.setAttribute('aria-controls', 'menu');
  // What the bar has no room for on a phone is in the menu too.
  for (const link of bar.querySelectorAll('.repo, .btn')) {
    const same = link.cloneNode(true);
    same.className = 'extra';
    nav.append(same);
  }
  const open = (yes) => {
    bar.classList.toggle('open', yes);
    button.setAttribute('aria-expanded', yes);
  };
  button.onclick = () => open(!bar.classList.contains('open'));
  nav.addEventListener('click', (e) => e.target.closest('a') && open(false));
  document.addEventListener('pointerdown', (e) => bar.contains(e.target) || open(false));
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !bar.classList.contains('open')) return;
    open(false);
    button.focus();
  });
  open(false);
  bar.classList.add('has-menu');
  bar.querySelector('.bar-in').append(button);
})();
