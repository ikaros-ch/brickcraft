// The wordmark builds itself once its picture has arrived.
const wordmark = document.querySelector('.wordmark');
const strip = new Image();
strip.onload = strip.onerror = () => wordmark.classList.add('go');
strip.src = 'img/wordmark-steps.webp';

// The words this script writes, in the page's language.
const say = document.documentElement.lang === 'el'
  ? { play: 'Αναπαραγωγή', pause: 'Παύση', added: 'Κομμάτια που προστέθηκαν', copy: 'Αντιγραφή εντολής', copied: 'Αντιγράφηκε', manual: 'Πατήστε Ctrl+C για αντιγραφή',
      count: (step, last, now, all) => `Βήμα ${step} από ${last}: προστέθηκαν ${now} κομμάτια, ${all} συνολικά` }
  : { play: 'Play', pause: 'Pause', added: 'Parts added', copy: 'Copy command', copied: 'Copied', manual: 'Press Ctrl+C to copy',
      count: (step, last, now, all) => `Step ${step} of ${last}: ${now} parts added, ${all} in all` };

// The step player: one render and one parts box per building step.
const added = [11, 14, 16, 17, 5, 14, 17, 17, 18, 24, 23, 16, 18, 13, 18, 15, 16, 16, 17, 12, 14, 14, 15, 13, 15, 11, 9, 12];
const kinds = [3,5,3,3,4,4,2,5,4,10,9,9,12,5,5,4,3,5,4,4,3,5,5,4,5,4,3,4];
// What each step adds, in words, for people who can't see the pictures.
const words = [
 "1 Baseplate 32 x 32, green, 3 Tile 2 x 2 with Groove, dark bluish gray, 7 Tile 2 x 2 with Groove, light bluish gray",
 "1 Brick 2 x 3, light bluish gray, 2 Brick 1 x 4, reddish brown, 9 Brick 1 x 4, dark bluish gray, 1 Door 1 x 4 x 6 Frame, dark bluish gray, 1 Door 1 x 4 x 6 Smooth with Square Handle Plinth, reddish brown",
 "1 Brick 1 x 1 Round with Hollow Stud, dark bluish gray, 2 Brick 1 x 1, dark bluish gray, 13 Brick 1 x 4, dark bluish gray",
 "2 Brick 1 x 1 Round with Hollow Stud, dark bluish gray, 14 Brick 1 x 4, dark bluish gray, 1 Brick 1 x 2, dark bluish gray",
 "1 Plant Tree Pyramidal 4 x 4 x 6.667 Type 1, dark green, 2 Plant Tree Pyramidal 4 x 4 x 6.667 Type 1, green, 1 Plant Bush, green, 1 Plant Bush, dark green",
 "1 Brick 2 x 3, dark bluish gray, 5 Brick 1 x 2, dark bluish gray, 2 Brick 1 x 1, dark bluish gray, 6 Brick 1 x 4, dark bluish gray",
 "8 Brick 1 x 1, dark bluish gray, 9 Fence Lattice 1 x 4 x 1, reddish brown",
 "3 Plant Flower, red, 3 Plant Flower, yellow, 2 Plant Flower, dark pink, 4 Brick 1 x 1, dark bluish gray, 5 Fence Lattice 1 x 4 x 1, reddish brown",
 "2 Brick 1 x 2, dark bluish gray, 2 Brick 1 x 1 Round with Hollow Stud, dark bluish gray, 6 Brick 1 x 1, dark bluish gray, 8 Fence Lattice 1 x 4 x 1, reddish brown",
 "1 Brick 1 x 2, light bluish gray, 1 Brick 1 x 4, dark bluish gray, 3 Brick 1 x 2, dark bluish gray, 3 Brick 1 x 3, light bluish gray, 1 Brick 1 x 3, tan, 6 Window 1 x 2 x 3 without Sill w/ Trans-Clear Glass (Complete), reddish brown, 1 Brick 2 x 3, light bluish gray, 4 Brick 1 x 1, dark bluish gray, 3 Brick 1 x 1, light bluish gray, 1 Brick 1 x 1, tan",
 "3 Brick 1 x 1, dark bluish gray, 1 Brick 1 x 1, light bluish gray, 2 Brick 1 x 1, tan, 6 Brick 1 x 2, light bluish gray, 3 Brick 1 x 2, tan, 1 Brick 1 x 2, dark bluish gray, 1 Brick 2 x 3, dark bluish gray, 2 Slope Brick 45 2 x 1 Inverted with Inner Stopper Ring, dark bluish gray, 4 Brick 1 x 1 Round with Hollow Stud, dark bluish gray",
 "3 Brick 1 x 1, light bluish gray, 1 Brick 1 x 1, dark bluish gray, 2 Brick 1 x 2, tan, 1 Brick 1 x 4, light bluish gray, 3 Brick 1 x 3, light bluish gray, 1 Brick 1 x 3, tan, 1 Brick 2 x 3, light bluish gray, 2 Slope Brick 45 2 x 1 Inverted with Inner Stopper Ring, dark bluish gray, 2 Slope Brick 45 2 x 1, dark bluish gray",
 "2 Brick 1 x 2, tan, 1 Brick 1 x 1, tan, 3 Brick 1 x 2, light bluish gray, 1 Brick 1 x 1, light bluish gray, 2 Brick 1 x 4, light bluish gray, 2 Brick 1 x 4, tan, 1 Brick 1 x 4, dark bluish gray, 1 Brick 2 x 4, tan, 1 Brick 1 x 2, white, 1 Brick 2 x 3, light bluish gray, 2 Slope Brick 45 2 x 1, dark bluish gray, 1 Brick 1 x 2, dark bluish gray",
 "3 Brick 1 x 4, dark bluish gray, 6 Brick 1 x 4, light bluish gray, 1 Brick 1 x 4, tan, 1 Brick 2 x 3, dark bluish gray, 2 Slope Brick 45 2 x 1, dark bluish gray",
 "4 Plate 6 x 6, reddish brown, 10 Brick 1 x 4, reddish brown, 2 Brick 1 x 2, reddish brown, 1 Brick 2 x 3, light bluish gray, 1 Slope Brick 45 2 x 1 Double, dark bluish gray",
 "6 Brick 1 x 2, white, 2 Brick 1 x 1, white, 6 Brick 1 x 1, reddish brown, 1 Brick 2 x 3, light bluish gray",
 "8 Brick 1 x 2, white, 2 Brick 1 x 1, white, 6 Brick 1 x 1, reddish brown",
 "6 Brick 1 x 1, reddish brown, 4 Brick 1 x 1, white, 3 Brick 1 x 2, white, 2 Window 1 x 2 x 2 without Sill w/ Trans-Clear Glass (Complete), reddish brown, 1 Brick 2 x 3, dark bluish gray",
 "6 Brick 1 x 1, reddish brown, 4 Brick 1 x 1, white, 2 Brick 1 x 2, white, 5 Window 1 x 2 x 2 without Sill w/ Trans-Clear Glass (Complete), reddish brown",
 "2 Brick 1 x 1, white, 6 Brick 1 x 1, reddish brown, 3 Brick 1 x 2, white, 1 Brick 2 x 3, light bluish gray",
 "6 Brick 1 x 1, white, 6 Brick 1 x 1, reddish brown, 2 Brick 1 x 2, white",
 "9 Brick 1 x 4, reddish brown, 1 Brick 2 x 4, reddish brown, 2 Brick 1 x 2, reddish brown, 1 Brick 1 x 2, white, 1 Brick 2 x 3, light bluish gray",
 "4 Brick 1 x 3, white, 2 Window 1 x 2 x 2 without Sill w/ Trans-Clear Glass (Complete), reddish brown, 6 Slope Brick 45 2 x 4, dark red, 2 Slope Brick 45 2 x 2, dark red, 1 Brick 2 x 2, dark bluish gray",
 "4 Brick 1 x 2, white, 2 Slope Brick 45 2 x 2, dark red, 6 Slope Brick 45 2 x 4, dark red, 1 Brick 2 x 2, light bluish gray",
 "4 Brick 1 x 1, white, 2 Brick 1 x 2, reddish brown, 6 Slope Brick 45 2 x 4, dark red, 2 Slope Brick 45 2 x 2, dark red, 1 Brick 2 x 2, light bluish gray",
 "2 Brick 1 x 2, reddish brown, 2 Slope Brick 45 2 x 2, dark red, 6 Slope Brick 45 2 x 4, dark red, 1 Brick 2 x 2, light bluish gray",
 "6 Slope Brick 45 2 x 4, dark red, 2 Slope Brick 45 2 x 2, dark red, 1 Brick 2 x 2, light bluish gray",
 "7 Slope Brick 45 2 x 2 Double, dark red, 2 Brick 2 x 2, light bluish gray, 1 Plate 2 x 2, dark bluish gray, 2 Brick 1 x 1 Round with Hollow Stud, dark bluish gray"
];
const last = added.length;
const byId = (id) => document.getElementById(id);
const frame = byId('frame');
const box = byId('parts-box');
const slider = byId('slider');
const play = byId('play');
const two = (n) => String(n).padStart(2, '0');
let timer = 0;

function show(step) {
  slider.value = step;
  frame.src = `img/house/${two(step)}.webp`;
  // The boxes are cut from BrickCraft's own instruction pages: ten parts to a row, one tile each.
  box.replaceChildren(...Array.from({ length: kinds[step - 1] }, (_, i) => {
    const tile = document.createElement('span');
    tile.style.backgroundImage = `url(img/parts/${two(step)}.webp)`;
    tile.style.backgroundPosition = `-${Math.round(12 + (i % 10) * 100.35)}px -${12 + Math.floor(i / 10) * 130}px`;
    return tile;
  }));
  box.setAttribute('aria-label', `${say.added}: ${words[step - 1]}`);
  byId('step-no').textContent = step;
  const sofar = added.slice(0, step).reduce((a, b) => a + b, 0);
  byId('count').textContent = say.count(step, last, added[step - 1], sofar);
}

function stop() {
  clearInterval(timer);
  timer = 0;
  play.textContent = say.play;
  byId('count').setAttribute('aria-live', 'polite');
}

play.addEventListener('click', () => {
  if (timer) return stop();
  preload();
  let step = Number(slider.value);
  if (step >= last) step = 1;
  show(step);
  play.textContent = say.pause;
  byId('count').setAttribute('aria-live', 'off');
  timer = setInterval(() => {
    const next = Number(slider.value) + 1;
    show(next);
    if (next >= last) stop();
  }, 450);
});

slider.addEventListener('input', () => {
  stop();
  show(Number(slider.value));
});

show(last);

// The gears turn, and the car drives, while the button says Pause.
for (const [film, button] of [['gears', 'turn'], ['drive', 'go']].map((pair) => pair.map(byId))) {
  button.addEventListener('click', () => (film.paused ? film.play() : film.pause()));
  film.addEventListener('play', () => (button.textContent = say.pause));
  film.addEventListener('pause', () => (button.textContent = say.play));
}

// Fetch every step's pictures when the player comes near, so dragging doesn't flicker.
let loaded = false;
function preload() {
  if (loaded) return;
  loaded = true;
  for (let step = 1; step <= last; step++) {
    new Image().src = `img/house/${two(step)}.webp`;
    new Image().src = `img/parts/${two(step)}.webp`;
  }
}
new IntersectionObserver((entries, observer) => {
  if (entries.some((e) => e.isIntersecting)) {
    preload();
    observer.disconnect();
  }
}, { rootMargin: '800px' }).observe(byId('steps'));

byId('copy').addEventListener('click', async (e) => {
  const button = e.currentTarget;
  try {
    await navigator.clipboard.writeText(byId('mcp').textContent);
    button.textContent = say.copied;
  } catch {
    button.textContent = say.manual;
    getSelection().selectAllChildren(byId('mcp'));
  }
  setTimeout(() => (button.textContent = say.copy), 2500);
});
