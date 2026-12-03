"""Terrain histories and inhabited outcomes for four medieval region studies."""

def _gesture(kind, chapter, cycles, strength, x, z, radius, bearing, **shape):
    return dict(kind=kind, chapter=chapter, cycles=cycles, strength=strength, x=x, z=z,
                radius=radius, bearing=bearing, **shape)

CASES = (
    dict(id="twinbank", title="Twinbank and the Broken Crossing",
         story="The ferry town kept the wool market on the west bank and the dye houses on the east until their lanes met at a bridge. A winter rupture threw the approaches out of level, leaving the two neighbourhoods to find another crossing.",
         terrain=dict(surface="coastal-estuary", substrate=2, variation=317),
         gestures=(
             _gesture("town", "Establish the wool market above the west landing", 8, 3, -20, 48, 190, 25),
             _gesture("town", "Establish the dyers on the eastern bank", 24, 3, 136, 48, 190, 150),
             _gesture("town", "Extend the western lanes beside the crossing", 22, 3, -20, 48, 190, 25),
             _gesture("fault", "Offset the paired bridge approaches", 8, 2.4, 56, 40, 140, 0),
             _gesture("ruin", "Damage the eastern approach and adjoining frontage", 15, 3, 72, 44, 100, 0),
         ),
         question="Can you trace both banks’ streets to the crossing and identify which buildings survive the winter rupture?",
         ambitions=(
             ("settlement", "Wool and dye trades give the two districts recognisably different kinds of frontage and reasons to exchange goods."),
             ("crossings", "A boat or cart can test bridge clearance and bank grade against its own passage requirements."),
             ("disturbance", "After the crossing fails, its edge loses traversability. Both banks retain building IDs while later ticks may reopen the ferry, repair the bridge or leave one quarter isolated."),
         )),
    dict(id="millvale", title="Millvale Abbey and the Drowned Fields",
         story="The abbey’s watermill brought oat strips and a hay meadow to terraces beside the brook. After a sudden rise in the millpond the lower strips lay under water, while the upper meadow kept the village in hay.",
         terrain=dict(substrate=2, variation=812),
         gestures=(
             _gesture("fault", "Raise a terrace lip beside the mill brook", 10, 3.4, 144, 160, 415, 0),
             _gesture("building", "Build the abbey watermill beside the brook", 15, 2.5, 176, 176, 75, 35, form="mill"),
             _gesture("farm", "Cultivate oat strips and the lower hay meadow", 20, 3, 210, 144, 205, 18),
             _gesture("flood", "Flood the downstream portion of the meadow", 12, 3.5, 162, 206, 60, 0),
         ),
         question="Can you follow the flood line from the drowned meadow to higher ground that could still feed the abbey?",
         ambitions=(
             ("settlement", "A monastic founding centre on dry ground grows a recognisable precinct, with the mill and field gates connected to it by working lanes."),
             ("agriculture", "Parcels retain identifiable strips, gates and dry lane access. Inundated crops fail or recover according to flood duration."),
             ("hydraulic-works", "Closing the sluice changes the measured head and diverted discharge through the millrace, redistributing water across the lower meadow."),
         )),
    dict(id="high-pass", title="The Watchtower at Scree Gate",
         story="A watchtower guarded the pack trail through a notch in the ridge, where drovers could turn their wagons on the sheltered shoulder. When the wall above the notch shed a fan of scree the old trail disappeared, and traffic shifted to a higher traverse.",
         terrain=dict(surface="coastal-estuary", substrate=1, variation=419),
         gestures=(
             _gesture("convergence", "Raise the spine above the watch", 23, 6, -420, 418, 600, 18),
             _gesture("rift", "Cut a transverse notch through the ridge", 14, 4.7, -356, 418, 350, 105),
             _gesture("building", "Raise a watchtower on the shoulder", 22, 3, -280, 230, 130, 35, form="tower"),
             _gesture("road", "Open the drovers’ approach to the pass", 28, 3, -356, 400, 410, 100),
             _gesture("talus", "Release scree into the pass", 13, 4.1, -356, 418, 370, 0),
         ),
         question="Can you pick out the old mountain pass and the fan of fallen rock that closed it?",
         ambitions=(
             ("landmarks", "A watch requirement selects a buildable shoulder overlooking the generated pack route, where the tower rises over successive construction stages."),
             ("slope-failure", "An undercut or fracture releases a connected rock mass and deposits measurable debris downslope while the surviving tower remains on its support."),
             ("routes", "A pack route meets its grade limit, loses access when buried, and can find a higher traverse. Pinned route segments retain their IDs and report any failed grades."),
         )),
    dict(id="salt-haven", title="Salt Haven after the Autumn Gale",
         story="Fishers built a landing in the lee of a sand spit and cut salt pans into the marsh behind it. The autumn gale overtopped the reed beds and shifted sand across the harbour mouth, leaving the boats a shallower approach.",
         terrain=dict(surface="coastal-estuary", substrate=1, variation=98),
         gestures=(
             _gesture("beach", "Build the foreshore of the harbour spit", 12, 2.3, -96, -256, 530, 250, form="crescent", spread=1.4),
             _gesture("port", "Establish the fishing landing inside the spit", 18, 3, -198, -221, 175, 95),
             _gesture("port", "Outfit a second landing at the outer anchorage", 18, 3, -288, -320, 175, 95),
             _gesture("herbs", "Establish the sheltered marsh fringe", 12, 2.7, -128, -120, 310, 36),
             _gesture("flood", "Drive a storm pulse into the reed beds", 8, 3.7, -128, -168, 320, 0),
             _gesture("wind", "Move loose spit sand across the harbour approach", 10, 3.5, -96, -256, 540, 78),
         ),
         question="Can you see shelter behind the spit and where the gale is silting up the way in?",
         ambitions=(
             ("economic-use", "Fishing and salt demand establish a landing in sheltered navigable water and salt pans on reachable tidal flats. The pans, boats and stores share access to the village."),
             ("coastal-dynamics", "An open sea boundary drives the surge, then the ebb. Measured depth across the marked approach falls below the fishing boat’s draft as transported sand accumulates."),
             ("succession", "Reeds persist on frequently flooded margins and give way to dry-land vegetation on the aggrading spit as exposure and salinity change."),
         )),
)

# The city has a separate full-format painting and its own gallery entry.
HARBOUR_CITY = dict(
    id="harbour-city", title="The Five Wards of Dunmere",
    story="A landing for fish and grain drew merchants to the estuary, where a quay market and an upland fair grew into adjoining wards. "
          "Workshops then spread behind the warehouses, and the last open ground above the harbour became a crowded residential quarter.",
    terrain=dict(surface="coastal-estuary", substrate=1, variation=22317, extent_m=1024),
    gestures=(
        _gesture("port", "Establish the grain quay and its waterfront stores", 24, 7, -185, -224, 145, 95),
        _gesture("town", "Grow the quay market behind the landing", 27, 8, -215, -177, 150, 25),
        _gesture("town", "Connect an upland fair to the waterside lanes", 26, 8, -250, -110, 150, 65),
        _gesture("town", "Settle the workshops west of the warehouses", 26, 8, -290, -185, 140, 110),
        _gesture("town", "Fill the ground between the wards with housing", 25, 8, -292, -120, 140, 150),
    ),
    question="Can you trace a street from the inland wards to the quay, and distinguish the dense markets from the waterfront warehouses?",
    ambitions=(
        ("economic-use", "Freight arriving by water supplies working warehouses and draws market traffic along specific streets."),
        ("settlement", "Scarce connected plots trigger infill, subdivision and rebuilding while retaining the identities of occupied blocks."),
    ),
)
