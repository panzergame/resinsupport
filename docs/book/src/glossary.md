# Glossary

The words this guide and the app use. For the parts of the printer itself, see also Prusa's
[resin printer glossary](https://help.prusa3d.com/article/glossary-sl1-cw1_125089).

## Printing

| Term | Meaning |
|---|---|
| **Resin** | The liquid that hardens under ultraviolet (UV) light. |
| **MSLA** | The kind of resin printer ResinSupport is for: an LCD screen masks a UV light, so a whole layer hardens at once. |
| **Curing** | Hardening resin with UV light. |
| **Exposure** | How long a layer is lit, in seconds. It depends on the resin, the printer and the layer height: start from your resin maker's values. |
| **Build plate** | The metal platform the print hangs from. It rises as the print grows. |
| **Film** | The clear, flexible bottom of the resin tank, often called FEP. Each new layer hardens against it. |
| **Peel** | Pulling a new layer off the film. The larger the layer, the harder it pulls. |
| **Lift**, **retract** | The plate rising to peel a layer, then coming back down for the next one. On the Object tab, *lift* is a model's height above the plate. |

## Preparing a print

| Term | Meaning |
|---|---|
| **STL** | A common 3D model file. It describes a surface as triangles, without units or colours. |
| **Slicing** | Cutting the models into layers, each an image for the printer's screen. |
| **Layer height** | How thick each layer is, often 0.05 mm. |
| **Bottom layers** | The first layers, exposed longer so the print sticks to the plate. |
| **Overhang** | A part that leans out over empty space, with little or nothing under it. |
| **Island** | A part of a layer with nothing under it: it starts in mid-air, and needs a support. |
| **Anti-aliasing** | Grey pixels along edges, to soften the steps between pixels and layers. See [Smoothing](slice-edition.md#smoothing). |
| **Dithering** | Lighting a pixel on only some layers, to stand in for a grey too dark to cure. |

## Supports

| Term | Meaning |
|---|---|
| **Support** | A structure that holds the model while it prints, and that you remove afterwards. |
| **Tip**, **joint**, **pillar**, **pillar base** | Its parts, from the model down. See [The parts of a support](support-edition.md#the-parts-of-a-support). |
| **Branch** | An extra tip that shares another support's pillar. |
| **Brace** | Struts that join neighbouring supports, so they don't sway. |
| **Raft** | A thin plate under a model's supports that holds them to the build plate. |
| **Label** | Text standing out of a raft, to tell prints apart. See [Label prints](object-edition.md#label-prints). |
