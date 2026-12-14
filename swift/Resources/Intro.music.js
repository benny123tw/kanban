// Kanban's first-launch intro, "Dawn". Rendered to Intro.m4a with Walzer at commit 45fb9de.
// The intro animation is timed to this score: at 96 bpm a bar is 2.5 s, the three cards land at
// 2.5 s, 3.75 s and 5.0 s, and the board resolves at 7.5 s. Change those times in both places.
import { note, rand, song, sound, stack } from "walzerjs";

const hall = (p) => p.roomsize(3.6).roomlp(5800).roomdim(1700).roompredelay(.03);
const comp = { threshold: -14, ratio: 1.8, attack: .03, release: .3 };
const master = { gain: 1.05, ceiling: -1, compressor: comp };
const feel = (p, key) => p.nudge(rand.seed(key).range(0, .008))
  .accent(rand.seed(key + .5).range(.88, 1));

const swell = hall(note("[d3,a3,e4]").slow(3).sound("supersaw")
  .unison(4).detune(.13).spread(.85).adsr(2.4, .6, .7, 1.2)
  .hpf(110).lpf(280).lpenv(2).lpattack(3).lpsustain(.8)
  .gain(.26).room(.35)).during("0-3");
const air = hall(note("[d4,f#4,a4]").slow(3).sound("warmPad")
  .adsr(2.2, .5, .8, 1.4).hpf(200).lpf(2600).gain(.16).room(.3)).during("0-3");

const cards = hall(note("<~ [f#4 ~ a4 ~] [d5 ~ ~ ~] ~ ~>").sound("marimba")
  .gain(1.1).hpf(160).pan("<.5 [.35 .5] .65 .5 .5>").room(.3)
  .delay(.14).delaytime(.3).delayfeedback(.2));
const ring = hall(note("<~ [f#5 ~ a5 ~] [d6 ~ ~ ~] ~ ~>").sound("sine")
  .fm(2).fmh(3.01).fmattack(.002).fmdecay(.3).fmsustain(.1)
  .adsr(.006, .9, .05, 1.2).hpf(500).gain(.4).room(.55)
  .delay(.2).delaytime(.3).delayfeedback(.3));
const bass = note("<~ [d2 ~ ~ ~] [g1 ~ ~ ~] ~ ~>").sound("triangle")
  .adsr(.01, .5, .4, .6).lpf(400).gain(.45);

const strike = stack(
  sound("<~ ~ ~ bassDrum ~>").lpf(500).gain(.5),
  note("<~ ~ ~ d1 ~>").sound("sine").penv(8).pdecay(.18).adsr(.02, 1.4, .12, 1.2)
    .shape(.08).gain(.7),
);
const piano = hall(note("<~ ~ ~ [d3,a3,f#4,c#5,e5] ~>").sound("grand")
  .gain(.6).room(.4));
const run = feel(hall(note("<~ ~ ~ [[d4 e4 f#4 a4 b4 d5 e5 f#5] [a5 b5 d6 ~] ~] ~>")
  .sound("harp").gain(.4).hpf(160).pan(.6).room(.42)), 2);
// A note slowed over several bars starts on a multiple of that many bars, so the held notes
// from bar 3 are written one item per bar and lengthened with gate instead.
const root = note("<~ ~ ~ d2 ~>").gate(1.5).sound("triangle").lpf(340)
  .adsr(.3, 1, .5, 2.2).gain(.5);
const bloom = hall(note("<~ ~ ~ [a3,c#4,f#4,b4,e5] ~>").gate(1.5).sound("supersaw")
  .unison(5).detune(.12).spread(.95).adsr(1, 2, .5, 2.6)
  .hpf(170).lpf(850).lpenv(1.3).lpattack(1.3).lpdecay(2.8).lpsustain(.3)
  .chorus(.2).gain(.38).room(.5));
const answer = hall(note("<~ ~ ~ ~ [~ a5 ~ f#5]>").sound("kalimba")
  .gain(.3).hpf(600).pan(.4).room(.5).delay(.25).delaytime(.45).delayfeedback(.35));

export default song({
  title: "Kanban intro (Dawn)", bpm: 96, bars: 5, loop: false, tail: 5, seed: 17,
  master,
}, { swell, air, cards, ring, bass, strike, piano, run, root, bloom, answer });
