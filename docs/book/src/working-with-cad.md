# Working with CAD

When you change a part in your CAD program after supporting it, you don't have to start again:
ResinSupport notices the STL changed and reads it again in place.

## Reload a changed model

In Object edition, a model whose STL file has changed since it was read shows a round arrow
before its eye on the **Models** card. ResinSupport checks the files every few seconds, and when
its window comes back to the front. A file saved again without changes doesn't count.

![The refresh arrow on a model whose file changed](images/models-card-reload.png)

Click the arrow, or **Reload** in the model's menu. The model:

- keeps its place: a lifted model goes back to the lift height, with its supports;
- keeps its label and its slicing settings;
- puts each support's tip back on the nearest point of the new surface that faces the same way
  (within 45°), at most twice the tip's contact diameter away.

The reload is one undo step.

## Detached tips

A tip that finds no surface nearby (the part it held was removed, or moved too far) stays where
it was, in the air. It's drawn in error, without a body, and left out of the slice. The status
bar counts it with the other supports in error.

To fix it, move the tip onto the model, or delete it. A project remembers which file each model
came from and which tips are detached.
