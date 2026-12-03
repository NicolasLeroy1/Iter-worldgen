"""A flowering island grown from a level tidal bed."""

CASES = (
    dict(id="saint-orras-isle", title="Saint Orra’s New Isle",
         story="The fishers who named this skerry saw black rock rise where their nets once dragged. "
               "They returned to find a pale strand around the rock and the first flowers on the new land.",
         terrain=dict(surface="level-seabed", substrate=0, variation=7),
         gestures=(
             dict(kind="vent", chapter="Raise the skerry", cycles=12, strength=5, x=0, z=0, radius=500, bearing=45),
             dict(kind="beach", chapter="Feed the new strand", cycles=6, strength=5, x=0, z=0, radius=600, bearing=45),
             dict(kind="herbs", chapter="Seed the island meadow", cycles=32, strength=5, x=0, z=0, radius=500,
                  bearing=45, flowering=True),
         ),
         question="Can you read dark volcanic rock, a pale strand and flowering land as three successive events?", ambitions=()),
)
