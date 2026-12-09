# kitchen-threads

The threads neuro-kitchen's data work is split over: rayon's pool on a desktop or a server, a pool
of web workers in a page built with threads (`+atomics`), one thread elsewhere. The same calls on
every platform, so a library runs its parallel loops without knowing where it runs.

Part of [kitchen](https://github.com/neuro-kitchen/kitchen), the shared core of the neuro-kitchen
apps (dsp-kitchen, lucem, garnish). Licensed MIT or Apache-2.0.
