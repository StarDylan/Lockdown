# Agent sounds

`code-red-intro.wav` and `code-red-loop.wav` are the CODE RED siren
(`src/sound.rs`). Both are cut from `Owlish/Sound Effects Pack/Scifi/siren.opus`
in [EternityForest/Free-SFX](https://github.com/EternityForest/Free-SFX), a
collection of public-domain sound effects released under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). The original is
from Owlish Media's
[Sound Effects Pack](https://opengameart.org/content/sound-effects-pack) on
OpenGameArt. No credit is required; this note is here so the source is known.

How they were made: decoded to 22,050 Hz mono 16-bit, then cut on whoop
boundaries (one whoop is 18,942 samples, about 0.859 s). The intro is the
four whoops from 1.264 s, where the siren fades in; the loop is the next six,
with a 30 ms crossfade so its end runs into its start. Both are scaled to a
peak of 35% of full scale. If they're ever recut, keep them whole whoops
(the tests check this), since the takeover's strobe follows the same beat.
