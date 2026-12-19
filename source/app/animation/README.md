# Humanoid animation and optional bones

A mapped hips bone is the only anchor required to bind the shared humanoid
animation player. All other humanoid bones are optional. A missing track or
bone keeps the corresponding model part in its authored rest pose. Native
models without mapped hips can still play model-specific tracks and springs.

Foot IK is available independently for each complete upper-leg, lower-leg,
and foot chain. Walking contact analysis requires both mapped feet; when
one is absent the remaining pose still plays without contact planting. Gaze
tracking uses whichever head, neck, and eye bones are available. Skeleton
debug lines connect mapped humanoid and skinned model-specific joints through
any intervening model nodes.

VRMA and canonical motion support the humanoid names in the VCA bone
contract, including hands, fingers, and toes. The PMX importer maps standard
MMD humanoid and finger names when present. The VMD motion importer samples its
own canonical rig for all 55 VCA humanoid slots, including standard finger,
toe, eye, jaw, and upper-chest tracks; its supported tracks are defined in
`vmd::SampledHumanBone`. Source files only drive slots for which they provide
recognizable MMD names.
Model-specific VMD bone tracks are bound by unique source name. Named VMD
morph tracks drive matching PMX vertex expressions or VRM 0/1 expression
morphs. A sibling named `FACIAL_<motion filename>.vmd` is played alongside
the matching body VMD; an imported animation carries that sibling into its
library folder. Unmatched names and unsupported PMX morph types are reported
in renderer diagnostics. VRM material and texture expression binds are not yet
applied.

Rig bone groups may overlap. Default contains all bones; each bone's primary
group selects its spring settings. Physics collision cells are symmetric: any
enabled pair between the bones' memberships permits a collision. When older
spring groups are migrated, a Body group follows mapped humanoid bones and the
previous cross-group collision choices are retained. Editing Body membership
turns it into an ordinary explicit group. Colliders approximate bones and
the body; impossible contacts at fixed roots and complex mesh geometry can
still clip.
