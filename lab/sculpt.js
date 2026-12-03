export const operations = {
  flood: ["Crue", "Une source alimente la nappe. L’eau se répartit entre les cellules suivant la hauteur de sa surface libre."],
  karst: ["Dissolution karstique", "L’eau dissout une galerie suivant le lit de roche. Une voûte assez mince finit par s’ouvrir."],
  fault: ["Rupture tectonique", "Le front avance suivant l’azimut. La lèvre droite monte, la gauche s’affaisse et les deux conservent leurs dépôts."],
  convergence: ["Convergence de plaques", "L’azimut oriente la limite entre plaques. En regardant dans ce sens, une chaîne se soulève à droite et une fosse se creuse à gauche."],
  rift: ["Rift continental", "Les deux flancs se soulèvent tandis que le fossé central s’affaisse. L’azimut fixe l’axe du rift."],
  transform: ["Faille transformante", "Les deux flancs coulissent parallèlement à la faille. Le flanc droit avance suivant l’azimut. Le décalage devient visible par pas d’une maille."],
  roots: ["Racines géantes", "Depuis le point planté, de grosses racines se ramifient dans le sous-sol et soulèvent la terre au-dessus de leur trajet. La couche Racines mesure leur épaisseur équivalente."],
  mycelium: ["Mycélium géant", "Un réseau de filaments progresse depuis le foyer, s’épaissit et soulève le sol. La couche Mycélium mesure son épaisseur équivalente."],
  giant_tree: ["Arbre géant", "Plantez sur une terre émergée. Le tronc prend de la hauteur, les branches portent une couronne plus large et les racines soulèvent légèrement le sol."],
  giant_mushroom: ["Champignons géants", "Un premier pied se dresse en terrain humide. Son chapeau s’élargit, puis d’autres champignons apparaissent autour du foyer."],
  forest: ["Forêt", "Un peuplement gagne du terrain depuis le point planté. Les semis s’établissent à des distances et à des dates différentes selon la variation et l’humidité."],
  herbs: ["Herbacées", "Un tapis herbacé se développe par plaques sur la terre émergée. La couche Herbacées indique la part du sol couverte."],
  beach: ["Plage de sable", "Placez le pinceau sur le rivage du niveau zéro. Chaque cycle apporte du sable mobile sur l’estran. L’azimut indique le côté exposé à la mer."],
  dune: ["Migration des dunes", "Orientez le vent sur une réserve de sable déposée par Plage de sable. Suivez le recul de la face exposée et le dépôt sous le vent."],
  succession: ["Succession forestière", "Placez le foyer au bord d’une forêt existante. Laissez plusieurs cycles aux semis pour gagner la clairière depuis les arbres porte-graines."],
  crystal: ["Croissance cristalline", "Orientez la fracture dans la roche. Une galerie ou un front déjà ouvert permet d’observer les cristaux au contact de l’air."],
  building: ["Chantier de bâtiment", "Sur un versant, le chantier déblaie l’amont et remblaie l’aval pour asseoir le bâtiment. Le moulin et la pêcherie cherchent une rive. Le refuge s’installe sur le plancher d’une chambre sèche accessible."],
  town: ["Croissance d’un bourg", "Placez un foyer sur un terrain sec. Chaque chantier aménage son assise au fil des cycles. Sur un versant, les maisons s’étagent le long des rues. Un second foyer sur l’autre rive peut susciter une traversée."],
  port: ["Port et débarcadère", "Placez le foyer près d’une rive, avec assez de rayon pour inclure la terre et l’eau. Les cycles font avancer le chantier du débarcadère et des bâtiments du port."],
  road: ["Route d’accès", "Marquez la destination à portée d’un centre existant. La route cherche une pente douce, puis les équipes déblaient l’amont et remblaient l’aval pour asseoir la chaussée. Suivez le terrassement en coupe."],
  farm: ["Exploitation agricole", "Placez la ferme à flanc de coteau et choisissez les champs ou le vignoble. En avançant les cycles, observez les cultures suivre les courbes de niveau et les replats se former dans la vue Relief 3D."],
  ruin: ["Mise en ruine", "Couvrez un quartier déjà bâti. Le rayon limite la zone touchée et les cycles endommagent les constructions existantes."],
  ward: ["Rempart de houle", "La houle arrache le fond au large. Devant l’enceinte, elle ralentit et dépose une levée en croissant."],
  vent: ["Bouche éruptive", "La bouche migre le long d’une fissure. Les coulées suivent les pentes et se figent. À la pulsation suivante, leurs levées dévient la lave."],
  talus: ["Éboulis", "Les grains quittent les pentes qui dépassent leur angle de repos. La cohésion du substrat freine leur départ."],
  runoff: ["Ruissellement", "L’eau rejoint le voisin le plus bas. Le débit accumulé arrache des grains, qui avancent d’une maille par cycle."],
  wind: ["Déflation éolienne", "Le vent prélève les grains exposés et les pousse vers l’aval. Les obstacles ralentissent leur transport."],
  resonance: ["Onde de résonance", "Un anneau part du centre et avance à chaque cycle. La matière arrachée se rassemble sur son bord extérieur."]
};
const number = n => Math.round(n).toLocaleString("fr-FR");
export const directed = kind => !["flood", "resonance", "talus", "runoff", "road", "ruin", "succession"].includes(kind);

export function processFigures(budget) {
  const counts = {
    centres_founded: "Centres fondés", structures_started: "Chantiers ouverts",
    structures_completed: "Ouvrages achevés", structures_damaged: "Ouvrages endommagés",
    routes_started: "Liaisons tracées", mineral_cells: "Cellules minéralisées",
  };
  const figures = Object.entries(counts).filter(([field]) => budget[field] != null && budget[field] > 0)
    .map(([field, label]) => label + " " + number(budget[field]));
  if (budget.structures_started != null && budget.moved_m3 > 0) {
    figures.push("Volume terrassé " + budget.moved_m3.toLocaleString("fr-FR", {maximumSignificantDigits: 3}) + " m³");
  }
  if (budget.kind === "dune" && budget.moved_m3 > 0 && budget.transport_m3_m > 0) {
    figures.push("Distance moyenne du transport " +
      (budget.transport_m3_m / budget.moved_m3).toLocaleString("fr-FR", {maximumFractionDigits: 1}) + " m");
  }
  if (!figures.length && !budget.muted && Object.keys(counts).some(field => budget[field] === 0)) {
    if (budget.kind === "road") return ["Aucun nouveau tracé ni terrassement sur cette période"];
    return [budget.kind === "crystal" ? "Aucune nouvelle cellule minéralisée" : "Aucun ouvrage commencé, achevé ou endommagé"];
  }
  return figures;
}
