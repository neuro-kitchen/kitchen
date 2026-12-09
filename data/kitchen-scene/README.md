# kitchen-scene

What a neuro-kitchen workspace shows, and how it lines up in time, as plain data:

- **Entities**: everything shown has a path (`/session/cam0/keypoints`) and a stable id (UUIDv7);
  its parts are instances (a unit, a ROI, a body part).
- **Archetypes and components**: what an entity is drawn as (a series, events, a video, keypoints)
  and the components that carry it (time, value, position, label, class, confidence).
- **The manifest** (`scene.json`): the entities of a session, where each one's data is (a result
  of the contract: type, format, path, content id), and how its time maps onto the reference
  timeline (a `TimeIndex` and an `Alignment` from kitchen-time). Versioned, with migrations.
- **Queries**: what a view asks for (an entity, a time query from its binding, a resolution).
- **Selection**: one per workspace; every view highlights it.

Reading the data and answering queries is kitchen-scene-store's (runtime); drawing it is the
views'. The schema is `standard/schemas/scene.json`.
