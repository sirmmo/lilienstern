# Le Mude

**[Play Le Mude](https://ingmmo.com/lilienstern/mude/)**: a game of Venetian and Genoese sea trade,
about 1400 to 1509, in English and Italian. Players are rival merchant houses of Venice and Genoa.
The Venetians bid at the *incanto* for the Republic's merchant galleys, the *mude* to Alexandria,
Beirut, Romania and the Black Sea, Flanders, Aigues-Mortes, Barbary and *al trafego*. Every house
loads spices, cloth and metals, insures its cargo, keeps *fattori* in the ports and waits for the
convoys. The Genoese charter private carracks and trade through their colonies of Chios, Pera, Caffa
and Famagusta. Storms, corsairs, plague, wars and embargoes stand in the way, and a dated history
(or a history of chance) moves prices, risks and routes. Play alone against computer houses, with a
campaign standing at the end, or online with 2 to 6 people on Lilienstern's room server.

The rules are a Rust crate (`crates/mude`), run in the browser as WebAssembly. Like Lilienstern's
other games they are deterministic, so online play is lockstep. The page (`web/mude`) draws the sea
as a portolan chart. The world's data (`games/mude/world`: ports, sea lanes, coasts, voyages,
goods, history) sits in plain files with stable ids, so other games can read it too.

## How a season goes

A turn is a **season**: spring (March to May), summer, autumn and winter. The game's year begins on
1 March, as Venice's did (*more veneto*). Each season you:

1. **Bid at the incanto** (Venetian houses), when the Senate auctions a voyage's galleys.
2. **Buy and sell** at home (Venice's Rialto, Genoa's Banchi) and, through your fattori, abroad.
3. **Load** your goods on a convoy that sails this season, and **order** goods to be bought at its
   markets and brought home.
4. **Insure** your cargo on each convoy.
5. **Send or recall fattori**, **charter a ship**, and **answer** the events that ask your house to
   decide.
6. **End the season.** Then the computer houses act, the incanto is decided, ships sail day by day
   (91 days a season), the markets move and wages are paid. Then the next season's history arrives,
   with the Senate's decrees.

The game lasts 5, 10, 20 or 40 years, or until 1509, from a start in **1400** (after Chioggia),
**1430** (Barsbay's monopoly, Thessalonica lost), **1450** (on the eve of 1453), **1470** (the long
Turkish war) or **1490** (Cyprus Venetian, da Gama on the way). A later start inherits the past:
who holds each port and which voyages run. At the end the houses are ranked by **standing**: their
fortune plus their honour (75 ducats a point).

## The incanto

Every year Venice rented out its merchant fleet. The great merchant galleys (galee grosse da mercato) were built in the state Arsenal and owned by the Commune; no private merchant owned one. Each year the Senate, advised by the Savi agli ordini and by merchants and consuls, voted a decree for each convoy (muda): how many galleys, the route, the ports of call and the days allowed in each, the departure date, the freight tariff, and the goods reserved to the galleys, above all spices, silk and other 'fine' goods (Doumerc 1996; Hocquet 1997; Stockly 1995).

Then the galleys were put up at public auction (incanto) at Rialto and each went to the highest bidder (Hocquet 1997). Only Venetian nobles could bid (Hocquet gives a minimum age of thirty), and the winner, the patrono, had to present three or four noble guarantors and prove his age before the Avogaria di Comun (Hocquet 1997; Judde de Lariviere 2004). Citizens could invest but could never be patrono. The patrono formed a company of 24 shares (carati): in 1444-52 a galley had 11-12 shareholders, in the 1520s only two (Judde de Lariviere 2004).

The bid did not buy the ship. It bought the right to sail it for one voyage and to collect the freight. Bids were made in lire di grossi (1 lira di grossi = 10 ducats) and swung with war and trade. Flanders galleys fetched about 92 lire each in 1398-1402 and about 161 in 1424-29, but barely 7 each in the war years 1429-32. The first Barbary galley in 1436 went for 351 lire, with a state subsidy of 1,200 ducats on top (Doumerc 1996). At first the bid was settled after the voyage, out of the freight. From 1438 a deposit of 100-400 ducats was required (Anichenko 2004, after Luzzatto).

The patrono paid for everything else. He hired about 200 men at wages fixed by the state: a Beirut galley of 1492 carried 226, of whom 181 were oarsmen and 26 crossbowmen (Anichenko 2004). He also fed the crew and loaded any merchant's goods at the official rates. Poor young nobles sailed as 'bowmen of the quarterdeck' (balestrieri della popa) (Lane 1973). The state lent money for the crew's advance pay, and when bids fell it added sweeteners: freight exemptions in 1415 and 1423, and in 1484 loans of 3,500 ducats a galley plus a one-third increase in freight rates (Doumerc 1996).

A capitano chosen by the state, not by the patroni, commanded the convoy. He was barred from trading, enforced the rules and could move cargo between galleys. If the galleys left Alexandria or Beirut late, he and the patroni were each fined 500 ducats (Anichenko 2004). Freight was often paid into one common chest for the whole convoy ('ad unum denarium'), and officials shared it out after the return (Hocquet 1997).

The system made the spice trade regular and safe. In the mid-fifteenth century, cargo on the galleys was insured at about 3%, while unarmed round ships paid about 10%, and 18-20% in the worst years (Doumerc 1996). Around 1500 the system declined: bids fell, wars requisitioned the galleys (Ottoman war 1499-1503, League of Cambrai 1509), and Portuguese pepper reached Lisbon. Sailings fell from 14-15 galleys a year in 1495-99 to 3-4 a year in 1510-14 (Judde de Lariviere 2004). The galleys' monopoly on spices was suspended in 1514 and abandoned in 1534. The last Alexandria and Beirut galleys sailed in the 1560s (Doumerc 1996; Judde de Lariviere 2004, citing Lane).

**In the game.** At the start of a voyage's auction season the Senate decrees its galleys: how
many (from the historical range, which events can change), the freight rates out and back, ducats
a ton, and the reserve, the lowest bid. The reserve falls through the century and turns negative
when the state had to pay a subsidy (the *dono*). Each galley is a lot. Two styles can be chosen
when the game is set up:

* **Sealed bids.** Each house bids in secret. The highest bid wins and pays what it bid. Ties go
  to the house with more honour, then to the earlier bid. A bid below the reserve withdraws it.
* **Ascending bids** (*all'incanto*, as at Rialto). Bids are public, and each must top the best by
  a step (25 ducats). At the hammer, the end of the season, the computer houses bid up to their
  own valuation. The winner pays the runner-up's bid plus a step, as in an open auction.

Only Venetian houses may bid. A galley nobody takes stays in the Arsenale, and a voyage with no
patrono does not sail. The winner pays the bid at once. (Historically it was settled after the
voyage, out of the freight. The game keeps it simple.)

A **patrono** pays his galley's crew and fitting when it sails. In return he collects the freight:
every merchant's goods on the convoy pay by the ton, out and back, into one common chest shared
among the patroni (*ad unum denarium*). That includes the many merchants who are not players. A
patrono's own goods are loaded first, up to his galleys' room, and each safe return earns him
honour. The page shows each lot's estimated freight less wages, so a bid can be weighed.

The voyages run on their historical calendars:

* **Alexandria and Beirut**: auctioned in spring, out in late summer, a month at the *muda*, home
  for the Christmas fair.
* **Romania and the Black Sea** (Constantinople and Tana): auctioned in spring, out in summer.
* **Flanders** (Southampton and Sluys) and **Aigues-Mortes**: auctioned in winter, out in spring;
  Flanders is a year away.
* **Barbary** (from 1436): auctioned in autumn, out in winter.
* ***Al trafego*** (from 1460): auctioned in summer, out in autumn.

## Goods, markets and fattori

Twenty goods are traded in their period units (see the table below). Each port where a good
changes hands has a price that wanders, returns towards its usual level, and moves when anyone
buys or sells: buying a market's depth in a season raises the price by about a third. Buying and
selling prices differ by a spread of 4%.

* **Fleets and fairs**: while a convoy of galleys lies in a port, what is sold there costs 10%
  more, as Lane described for the *muda* at Alexandria and Beirut.
* **Commission agents and fattori**: without a fattore of your own, goods sold or bought abroad
  pass through a commission agent, who takes 4%. A **fattore** takes 1.5%. He costs 150 ducats to
  send and 60 a season, half that in your own city's colonies. He trades for the house in any
  season, buying before the galleys come and prices rise, and keeps a **fondaco**: goods bought
  there wait for the next convoy, which loads them first. Fattori can die of plague and be
  arrested when a port is taken (their fondaco seized).
* **Fine goods**: Venetian law reserved spices, silk and silver (*merci sottili*) to the galleys.
  A Venetian house cannot load them on a private ship; a Genoese house can.
* **Credit**: a house can go into the red through wages and other charges, and pays 3% a season on
  the overdraft. **Forced loans** (*prestiti*) to the Monte, which wars bring, pay 1.25% a season
  and count at 60% of their face value in a house's fortune, about what Monte credits fetched.

## Insurance and the sea

Every day at sea a ship may meet trouble. The chance depends on the sea (the Archipelago, the
Barbary coast and the Ocean are worse than the Adriatic), on wars and events, and on winter, which
makes it two and a half times likelier and mostly storms. A convoy of armed galleys meets less than
half the trouble a lone ship does. A storm may sink a ship or delay it and spoil goods. Corsairs may
take a ship; galleys usually beat them off, which earns their patroni honour. When a galley of a
convoy is lost, a share of every house's goods on board goes with it.

**Venetian marine insurance** was written at Rialto by private underwriters, each signing for a
sum at a percentage premium. Around 1454–1461 galley cargoes paid about 3% and unarmed ships about
10%; in bad years ships paid 18–20% while galley premiums hardly moved (Doumerc 1996). A 1396 policy
on Venetian galleys for Majorca paid 1.5%, against 3–4% for round ships (Ceccarelli 2007, from the
Datini archive). In the game the underwriters quote each convoy's premium, out and back, as the
expected loss on the voyage's legs now (risk, season, wars) times 1.35, plus 1%. A house chooses
its cover, from 0 to 100% of its goods' value, and pays the premium on each leg as it sails. If
goods are lost, the underwriters pay that share. With the game's numbers a galley voyage costs
about 1–2% a way to insure, and a lone ship 5–9%.

## Genoa

Genoese houses cannot bid for Venice's galleys, and Venetian galleys carry only Venetians' goods.
A Genoese house **charters** a private carrack (600–700 tons) for one of Genoa's lines: Chios and
Phocaea (alum, mastic), Pera and Caffa (grain, silk, wax, hides), the West (Cadiz, Lisbon,
Southampton, Sluys: alum out, wool and cloth back), Alexandria, Tunis, and Famagusta while it was
Genoese (1374–1464). The charter costs an advance of a tenth of the ship's hire. The house's goods
then pay the hire by the ton (2–3 ducats, far less than galley freight), and the rest of the hold
is let to other merchants, whose freight the house collects. The ship sails when the house wants,
alone and slower, and the sea finds it more often. Genoa's colonies (Chios, Pera, Caffa, Famagusta,
Phocaea) are cheaper for its fattori, until the Ottomans take them. Venetian houses can also charter
round ships for bulk goods: the cotton cogs of Syria, and ships to Crete for malmsey.

## The history

Sixty dated events, from the plague of 1400 to Agnadello in 1509. Every date was checked against
the source given (most are Wikipedia in English or Italian, with Treccani, British History Online's
calendars of Venetian state papers and scholarly articles). Each event carries a rule effect, a
decision for the houses, or both. Events before a game's start leave their lasting effects only.
In a **history of chance** the events still to come are shuffled within their quarter-century,
keeping chains in order (Pera falls after Constantinople, the treaty of 1454 after both), and are
told as fiction, without names or dates. Each event's `date_note` in `games/mude/world/timeline.toml`
says where the sources disagree. A few remain uncertain:

* Tana's fall (1475, or 1471);
* the start of Barsbay's spice monopoly (1426 to 1432; the game takes 1428);
* the galleys *al trafego* (1460, or 1490 in Horii 2003);
* the ban on Turkish alum (Pius II, or Paul II in 1464);
* the plague years in Venice (from a popular chronology, to be checked against Pullan).

| Date | Event | In the game | Source |
|---|---|---|---|
| 1400 | Plague in Venice; ships from Ragusa turned away | plague at venezia for 2 seasons; plague at ragusa for 2 seasons; food at venezia ×1.15 for 2 seasons | [History Walks Venice: A chronology of the black plague in Venice](https://historywalksvenice.com/article/the-black-plague/a-chronology-of-the-black-plague-in-venice/) |
| 1400–1475 | The Black Sea slave trade | history only: never a commodity or a mechanic | [Black Sea slave trade (Wikipedia)](https://en.wikipedia.org/wiki/Black_Sea_slave_trade) |
| 1400-12–1401-03 | Timur sacks Damascus | spice at beirut ×1.25 for 8 seasons; silk at beirut ×1.3 for 8 seasons; trade on beirut ×0.8 for 8 seasons | [Siege of Damascus (1400) (Wikipedia)](https://en.wikipedia.org/wiki/Siege_of_Damascus_(1400)) |
| 1402 | Venetian state galleys call at Aigues-Mortes | aiguesmortes galleys begin | [Calendar of State Papers, Venice, vol. 1: 1400-1410 (British History Online)](https://www.british-history.ac.uk/cal-state-papers/venice/vol1/pp39-52) |
| 1403-08-10 | Boucicaut's Genoese fleet sacks Beirut | goods seized at beirut (50%); danger levant ×1.6 for 4 seasons; a choice for venetian houses: Ask the Senate for letters of reprisal against Genoa / Write the loss off | [Jean II Le Maingre (Boucicaut) (Wikipedia)](https://en.wikipedia.org/wiki/Jean_II_Le_Maingre) |
| 1403-10-07 | Carlo Zeno defeats Boucicaut off Modon | danger ionian ×0.85 for 8 seasons; danger aegean ×0.85 for 8 seasons | [Battle of Modon (1403) (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Modon_(1403)) |
| 1407-04-23 | Genoa founds the Bank of San Giorgio | rebate 0.5 d./t on scio for 20 seasons; rebate 0.5 d./t on ponente for 20 seasons; rebate 0.5 d./t on levante for 20 seasons | [Bank of Saint George (Wikipedia)](https://en.wikipedia.org/wiki/Bank_of_Saint_George) |
| 1409-07-31 | Venice buys Zara and Dalmatia | zara to venezia; forced loan 3% (venetian) | [Zadar (Wikipedia)](https://en.wikipedia.org/wiki/Zadar) |
| 1409-09 | Genoa throws out its French governor | danger tyrrhenian ×0.9 for 8 seasons | [Dogi della Repubblica di Genova (Wikipedia, Italian)](https://it.wikipedia.org/wiki/Dogi_della_Repubblica_di_Genova) |
| 1415-08-21 | Portugal takes Ceuta | danger atlantic ×1.3 for 4 seasons; danger barbary ×1.2 for 4 seasons | [Conquest of Ceuta (Wikipedia)](https://en.wikipedia.org/wiki/Conquest_of_Ceuta) |
| 1416-05-29 | Pietro Loredan destroys the Ottoman fleet at Gallipoli | danger straits ×0.8 for 12 seasons; danger aegean ×0.85 for 12 seasons | [Battle of Gallipoli (1416) (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Gallipoli_(1416)) |
| 1421-11–1435-12-27 | Genoa submits to the Duke of Milan | danger tyrrhenian ×1.2 for 24 seasons | [Dogi della Repubblica di Genova (Wikipedia, Italian)](https://it.wikipedia.org/wiki/Dogi_della_Repubblica_di_Genova) |
| 1423-04 | Doge Mocenigo's farewell speech | —a choice for venetian houses: Side with the old doge: trade, not war / Back Foscari's party, and its war loans | [Tommaso Mocenigo (Wikipedia, Italian)](https://it.wikipedia.org/wiki/Tommaso_Mocenigo) |
| 1423-09-14 | Venice takes over Thessalonica | forced loan 4% (venetian); danger aegean ×1.4 for 26 seasons; danger straits ×1.4 for 26 seasons | [Siege of Thessalonica (1422-1430) (Wikipedia)](https://en.wikipedia.org/wiki/Siege_of_Thessalonica_(1422%E2%80%931430)) |
| 1423-10 | Venice founds the first permanent lazaretto | —a choice for venetian houses: Give 100 ducats to the new Lazzaretto / Keep your ducats | [Lazzaretto Vecchio (Wikipedia)](https://en.wikipedia.org/wiki/Lazzaretto_Vecchio) |
| 1426-07-07 | Barsbay's army captures King Janus at Khirokitia | danger levant ×1.5 for 4 seasons; sugar at famagosta ×1.3 for 6 seasons | [Battle of Khirokitia (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Khirokitia) |
| 1428 | Sultan Barsbay makes pepper a state monopoly | spice at alessandria ×1.35 for 20 seasons; spice at beirut ×1.25 for 20 seasons; pepper at venezia ×1.15 for 12 seasons; a choice for venetian houses: Buy the Sultan's pepper at his price, to keep the peace / Refuse, and let the consul protest | [Barsbay (Wikipedia)](https://en.wikipedia.org/wiki/Barsbay) |
| 1430-03-29 | Thessalonica falls to Murad II | danger aegean ×0.8 for 4 seasons; honour -0.5 (venetian) | [Siege of Thessalonica (1422-1430) (Wikipedia)](https://en.wikipedia.org/wiki/Siege_of_Thessalonica_(1422%E2%80%931430)) |
| 1431-08-27 | Pietro Loredan defeats the Genoese off Rapallo | danger tyrrhenian ×1.8 for 8 seasons; danger ionian ×1.3 for 8 seasons; trade on fiandra ×0.4 for 8 seasons | [Battaglia di Rapallo (1431) (Wikipedia, Italian)](https://it.wikipedia.org/wiki/Battaglia_di_Rapallo_(1431)) |
| 1433-05 | Peace of Ferrara | danger tyrrhenian ×0.85 for 4 seasons | [Wars in Lombardy (Wikipedia)](https://en.wikipedia.org/wiki/Wars_in_Lombardy) |
| 1435-12-27 | After Ponza, Genoa throws off Milanese rule | danger spain ×1.4 for 12 seasons | [Battle of Ponza (1435) (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Ponza_(1435)) |
| 1436-12-10 | Venice starts the galleys of Barbary | barberia galleys begin | [Muda (convoy) (Wikipedia)](https://en.wikipedia.org/wiki/Muda_(convoy)) |
| 1437-11-27–1438-02 | The Byzantine emperor sails to Italy on Venetian galleys | —a choice for venetian houses: Put a galley of the house at the Emperor's service / Keep to trade | [Maarten Halff, 'The Pope's Agents in Constantinople: Eugenius IV's Legation on the Eve of the Council of Ferrara-Florence (1438-1439)'](https://journals.uco.es/mediterranea/article/download/12254/11552/17821) |
| 1439-07-06 | The Union of the Churches at Florence | honour 0.5 (venetian); danger straits ×1.2 for 12 seasons | [Council of Florence (Wikipedia)](https://en.wikipedia.org/wiki/Council_of_Florence) |
| 1444-11-10 | The crusade ends in disaster at Varna | danger straits ×1.5 for 8 seasons; danger blacksea ×1.3 for 8 seasons; a choice for all houses: Subscribe to the crusade's fleet / Keep your ducats | [Crusade of Varna (Wikipedia)](https://en.wikipedia.org/wiki/Crusade_of_Varna) |
| 1453-05-29 | Constantinople falls to Mehmed II | costantinopoli to ottoman; goods seized at costantinopoli (60%); costantinopoli closed for 4 seasons; danger straits ×2.5 for 8 seasons; danger blacksea ×1.8 for 12 seasons; silk at venezia ×1.3 for 8 seasons; wax at venezia ×1.2 for 8 seasons; a choice for venetian houses: Lend to the Republic for a relief fleet / Keep your ducats | [Fall of Constantinople (Wikipedia)](https://en.wikipedia.org/wiki/Fall_of_Constantinople) |
| 1453-06-01 | Genoese Pera surrenders to the sultan | pera to ottoman; goods seized at pera (70%); danger straits ×1.5 for 8 seasons; duty 3 d./t on caffa; a choice for genoese houses: Petition the Sultan for the goods of your house / Write them off | [Galata (Wikipedia)](https://en.wikipedia.org/wiki/Galata) |
| 1453 | The Bank of San Giorgio takes over Genoa's colonies | duty 2 d./t on caffa | [Bank of Saint George (Wikipedia)](https://en.wikipedia.org/wiki/Bank_of_Saint_George) |
| 1454-04-18 | Venice makes peace and trade terms with Mehmed II | costantinopoli reopens; duty 2 d./t on romania | [Treaty of Constantinople (1454) (Wikipedia)](https://en.wikipedia.org/wiki/Treaty_of_Constantinople_(1454)) |
| 1455 | Genoa loses Phocaea's alum; Chios pays tribute | focea to ottoman; alum at all ×1.15; duty 1 d./t on scio | [Phocaea (Wikipedia)](https://en.wikipedia.org/wiki/Phocaea) |
| 1456–1457-08-23 | Anti-Italian riots in London; the Italians leave for Winchester | londra closed for 6 seasons; wool at antona ×1.1 for 6 seasons | [Calendar of State Papers, Venice, vol. 1: 1451-1460 (British History Online)](https://www.british-history.ac.uk/cal-state-papers/venice/vol1/pp74-92) |
| 1458–1464 | Papal licences and absolutions for trade with the 'Saracens' | duty 1 d./t on alessandria for 24 seasons; duty 1 d./t on beirut for 24 seasons; a choice for all houses: Buy a papal licence for the house's voyages / Sail without one, and seek absolution later | [J. Hill, The Papacy and the Eastern Mediterranean 1305-1362 (PhD thesis, University of Leeds)](https://etheses.whiterose.ac.uk/id/eprint/19791/1/J%20Hill%20-%20The%20Papacy%20and%20the%20Eastern%20Mediterranean%201305-1362.pdf) |
| 1460 | The galleys 'al trafego' begin | trafego galleys begin | [Muda (convoy) (Wikipedia)](https://en.wikipedia.org/wiki/Muda_(convoy)) |
| 1462 | Alum found at Tolfa; the pope bans Turkish alum | alum at focea ×0.8; alum at scio ×0.85; a choice for genoese houses: Buy the Pope's alum of Tolfa, as the Church commands / Keep buying Turkish alum, and risk the censure | [Tolfa (Wikipedia)](https://en.wikipedia.org/wiki/Tolfa) |
| 1463-07-28–1479-01-25 | Venice goes to war with the Ottomans | costantinopoli closed for 62 seasons; romania galleys stop; danger aegean ×1.8 for 62 seasons; forced loan 8% (venetian) | [Ottoman-Venetian War (1463-1479) (Wikipedia)](https://en.wikipedia.org/wiki/Ottoman%E2%80%93Venetian_War_(1463%E2%80%931479)) |
| 1464 | James II takes Famagusta back from Genoa | famagosta to cyprus; famagosta galleys stop | [Rome Art Lover: Cyprus (Famagusta)](https://www.romeartlover.it/Cipro1.html) |
| 1468 | Venice opens the Lazzaretto Nuovo | danger adriatic ×0.95 | [Lazzaretto Nuovo (Wikipedia, Italian)](https://it.wikipedia.org/wiki/Lazzaretto_Nuovo) |
| 1470-07-12 | Negroponte falls to Mehmed II | negroponte to ottoman; goods seized at negroponte; negroponte closed; danger aegean ×1.3 for 12 seasons; a choice for venetian houses: Lend for a fleet to win it back / Keep your ducats | [Siege of Negroponte (1470) (Wikipedia)](https://en.wikipedia.org/wiki/Siege_of_Negroponte_(1470)) |
| 1475-06-06 | Caffa surrenders to the Ottomans | caffa to ottoman; goods seized at caffa; caffa closed; caffa galleys stop; wax at venezia ×1.2 for 8 seasons; wheat at genova ×1.2 for 8 seasons | [Caffa (Wikipedia)](https://en.wikipedia.org/wiki/Caffa) |
| 1475 | The Ottomans take Tana | tana to ottoman; goods seized at tana; tana closed | [Crimean Campaign (1475) (Wikipedia)](https://en.wikipedia.org/wiki/Crimean_Campaign_(1475)) |
| 1475 | The Italian slave trade from the Black Sea ends | history only: never a commodity or a mechanic | [Black Sea slave trade (Wikipedia)](https://en.wikipedia.org/wiki/Black_Sea_slave_trade) |
| 1479-01-25 | Peace of Constantinople | costantinopoli reopens; romania galleys begin; forced loan 3% (venetian) | [Treaty of Constantinople (1479) (Wikipedia)](https://en.wikipedia.org/wiki/Treaty_of_Constantinople_(1479)) |
| 1480-07-28–1481-09-10 | The Ottomans land at Otranto | danger adriatic ×1.6 for 4 seasons; danger ionian ×1.4 for 4 seasons | [Ottoman invasion of Otranto (Wikipedia)](https://en.wikipedia.org/wiki/Ottoman_invasion_of_Otranto) |
| 1485 | Plague kills a doge; Venice creates its health office | plague at venezia for 3 seasons; all at venezia ×0.95 for 2 seasons | [History Walks Venice: A chronology of the black plague in Venice](https://historywalksvenice.com/article/the-black-plague/a-chronology-of-the-black-plague-in-venice/) |
| 1488-02–1488-05 | Bruges imprisons Maximilian; merchants turn to Antwerp | sluis closed for 2 seasons; all at sluis ×0.85 for 4 seasons | [Flemish revolts against Maximilian of Austria (Wikipedia)](https://en.wikipedia.org/wiki/Flemish_revolts_against_Maximilian_of_Austria) |
| 1488-02-04–1488-12 | Bartolomeu Dias rounds the Cape of Good Hope | spice at lisbona ×0.95 | [Bartolomeu Dias (Wikipedia)](https://en.wikipedia.org/wiki/Bartolomeu_Dias) |
| 1489-02-26 | Caterina Cornaro cedes Cyprus to Venice | famagosta to venezia | [Catherine Cornaro (Wikipedia)](https://en.wikipedia.org/wiki/Catherine_Cornaro) |
| 1492-01-02–1492-10-12 | Granada falls; Columbus sails west | malaga to castile | [Fall of Granada (Wikipedia)](https://en.wikipedia.org/wiki/Fall_of_Granada) |
| 1498-05-20–1499-09 | Vasco da Gama reaches Calicut | spice at venezia ×1.1 for 4 seasons | [Vasco da Gama (Wikipedia)](https://en.wikipedia.org/wiki/Vasco_da_Gama) |
| 1499-08-12–1499-08-25 | Defeat at Zonchio; Lepanto lost | danger ionian ×2 for 16 seasons; danger aegean ×1.8 for 16 seasons; forced loan 8% (venetian); trade on alessandria ×0.7 for 16 seasons; costantinopoli closed for 16 seasons | [Battle of Zonchio (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Zonchio) |
| 1500-08-09–1500-08-16 | Modon and Coron, the 'eyes of the Republic', are lost | modone to ottoman; corone to ottoman; goods seized at modone; goods seized at corone; modone closed; corone closed | [Battle of Modon (1500) (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Modon_(1500)) |
| 1501-06-23–1501-07-27 | Cabral's ships unload spices at Lisbon | spice at lisbona ×0.6; spice at sluis ×0.85; spice at antona ×0.85; spice at londra ×0.85 | [2nd Portuguese India Armada (Cabral, 1500) (Wikipedia)](https://en.wikipedia.org/wiki/2nd_Portuguese_India_Armada_(Cabral,_1500)) |
| 1501-07 | Priuli foresees the ruin of Venice's spice trade | pepper at venezia ×1.5 for 4 seasons; trade on alessandria ×0.7; trade on beirut ×0.8; alessandria reserve -500; beirut reserve -400 | [Alessandro Giraudo, 'Cannons, spices, timber and diplomacy: the conflict between Venice-Mamluks and the Portuguese Empire', Nuova Antologia Militare 23 (2025)](https://www.nam-sism.org/Articoli/Articoli%202025/NAM%2023%20articoli/NAM%20n.23%20INS.%203%20GIRAUDO%20The%20Conflict%20between%20Venice-Mamluks%20and%20the%20Portuguese%20Empire.pdf) |
| 1502-12-05 | Venice creates a commission on the spice crisis | —a choice for venetian houses: Pay towards the Giunta's envoy to the Sultan / Keep your ducats | [Alessandro Giraudo, 'Cannons, spices, timber and diplomacy' (Nuova Antologia Militare, 2025)](https://www.nam-sism.org/Articoli/Articoli%202025/NAM%2023%20articoli/NAM%20n.23%20INS.%203%20GIRAUDO%20The%20Conflict%20between%20Venice-Mamluks%20and%20the%20Portuguese%20Empire.pdf) |
| 1503-05-20 | Peace with Bayezid II | costantinopoli reopens | [Ottoman-Venetian War (1499-1503) (Wikipedia)](https://en.wikipedia.org/wiki/Ottoman%E2%80%93Venetian_War_(1499%E2%80%931503)) |
| 1504-02-05–1504-03 | Galleys come home empty; Venice thinks of a Suez canal | spice at alessandria ×2 for 2 seasons; trade on alessandria ×0.3 for 2 seasons; trade on beirut ×0.5 for 2 seasons | [Alessandro Giraudo, 'Cannons, spices, timber and diplomacy' (Nuova Antologia Militare, 2025)](https://www.nam-sism.org/Articoli/Articoli%202025/NAM%2023%20articoli/NAM%20n.23%20INS.%203%20GIRAUDO%20The%20Conflict%20between%20Venice-Mamluks%20and%20the%20Portuguese%20Empire.pdf) |
| 1505-05–1507 | Venetian consul chained in Cairo; galleys flee Alexandria empty | alessandria closed for 8 seasons; goods seized at alessandria (50%) | [Yutaka Horii, 'The Mamluk Sultan Qansuh al-Ghawri (1501-16) and the Venetians in Alexandria', Orient 38 (2003)](https://www.jstage.jst.go.jp/article/orient1960/38/0/38_0_178/_pdf) |
| 1508-12-10 | The League of Cambrai is formed against Venice | forced loan 10% (venetian); danger adriatic ×1.3; all at venezia ×0.95 for 4 seasons | [League of Cambrai (Wikipedia)](https://en.wikipedia.org/wiki/League_of_Cambrai) |
| 1509-02-03 | The Portuguese destroy the Mamluk fleet at Diu | spice at alessandria ×1.3; spice at beirut ×1.2; trade on alessandria ×0.8 | [Battle of Diu (1509) (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Diu_(1509)) |
| 1509-05-14 | Venice is routed at Agnadello | forced loan 10% (venetian); all at venezia ×0.9 for 4 seasons | [Battle of Agnadello (Wikipedia)](https://en.wikipedia.org/wiki/Battle_of_Agnadello) |


### The slave trade

Le Mude is set in a world where people were bought and sold. Through Genoese Caffa and the Venetian and Genoese quarter at Tana, Italian merchants bought Circassians, Tatars, Abkhaz, Mingrelians, Russians and others taken in war and raids or sold by families in poverty, and shipped them to Constantinople, Crete, Venice, Genoa, Catalonia and above all to Mamluk Egypt, where boys were trained as slave soldiers. Girls and women were mostly sold in Italy and Spain as domestic servants and were often sexually exploited. Historians work from incomplete notarial and tax records: one estimate cited in reference works is about 2,000 people a year sent to Egypt, and enslaved people may have made up 4-5 per cent of Genoa's population in the fifteenth century. Genoa and Venice taxed and regulated this trade; they did not oppose it. After 1475 it continued under Ottoman and Crimean control for three more centuries. The game records this history in its timeline, but it does not let players buy, carry or sell people. Turning human beings into a cargo line with a price would repeat, as entertainment, the logic that made the trade possible.

Sources: [Black Sea slave trade (Wikipedia)](https://en.wikipedia.org/wiki/Black_Sea_slave_trade); [Review of Hannah Barker, That Most Precious Merchandise: The Mediterranean Trade in Black Sea Slaves, 1260-1500 (Reviews in History, no. 2394)](https://reviews.history.ac.uk/review/2394/print); [Crimean-Nogai slave raids in Eastern Europe (Wikipedia)](https://en.wikipedia.org/wiki/Crimean%E2%80%93Nogai_slave_raids_in_Eastern_Europe); [Caffa (Wikipedia)](https://en.wikipedia.org/wiki/Caffa); [Giosafat Barbaro (Wikipedia)](https://en.wikipedia.org/wiki/Giosafat_Barbaro); Hannah Barker, That Most Precious Merchandise: The Mediterranean Trade in Black Sea Slaves, 1260-1500 (University of Pennsylvania Press, 2019).

## The world's data

* **Ports** (`games/mude/world/ports.geojson`): 42 ports, each with its modern English and Italian
  names, the name merchants used then (Barutti, Antona, La Schiusa, Scio, Trabisonda...), its
  Wikidata item (CC0) and its Pleiades place (CC BY) where the ancient site is the same.
  Coordinates are Wikidata's. `games/mude/world/README.md` has the details and the uncertain ones.
* **Coasts** (`coast.geojson`, `rivers.geojson`): Natural Earth (public domain), clipped and
  simplified. **Sea lanes** (`lanes.geojson`): 62 legs, routed over the sea, by A* on a raster of
  Natural Earth's land, with the straits opened by hand. Both are built by `tools/mude-world.py`.
* **Powers** (`powers.toml`): who held each port in 1400. The timeline changes them: Zara to Venice
  in 1409; Constantinople, Pera, Phocaea, Negroponte, Caffa, Tana, Modon and Coron to the Ottomans;
  Famagusta to Cyprus, then Venice; Malaga to Castile.
* **Voyages** (`routes.toml`): the seas, the legs, the mude and the private lines, with their
  years, calendars, galleys, capacity (240 tons a great galley; Doumerc 1996, Anichenko 2004),
  speed, freight, wages, reserves and other merchants' tonnage. The freight rates, wages and
  tonnages are the game's estimates: no per-unit galley freight tariff for the period was found
  online. They are set so that a galley's value at the incanto falls through the century, as the
  bids did. Flanders galleys fetched about 920 ducats each in 1398–1402 and 1,610 in 1424–29, but
  70 in the war years 1429–32. The first Barbary galley of 1436 went for 3,510 ducats with a state
  subsidy of 1,200 (Doumerc 1996).
* **Goods** (`goods.toml`), in their period units: the *carica* of spices (400 *libbre sottili*,
  about 120 kg), the *cantaro*, the *migliaio grosso* (about 477 kg), the *staio* of grain (about
  83 litres), the *botte*, the *pezza* of cloth, the English *sack* of wool, the *marca* of silver.
  Prices are ducats a unit, about 1450:

| Good | Unit (about) | Galley-only for Venetians | Cheapest at (ducats) | Venice | Dearest at |
|---|---|---|---|---|---|
| Pepper | carica (120 kg) | yes | alessandria 36 | 52 | londra 67 |
| Ginger | carica (120 kg) | yes | alessandria 34 | 52 | antona 66 |
| Cinnamon | carica (120 kg) | yes | alessandria 75 | 115 | londra 138 |
| Cloves | carica (120 kg) | yes | beirut 280 | 470 | londra 550 |
| Nutmeg and mace | carica (120 kg) | yes | alessandria 220 | 360 | londra 430 |
| Sugar | cantaro (225 kg) | no | famagosta 19 | 33 | londra 44 |
| Cotton | cantaro (185 kg) | no | beirut 17 | 31 | genova 32 |
| Raw silk | cento libbre (30 kg) | yes | tana 105 | 185 | venezia 185 |
| Alum | cantaro (47.6 kg) | no | focea 0.75 | 1.6 | sluis 2.4 |
| Mastic | cantaro (48 kg) | no | scio 16 | 33 | sluis 40 |
| Wax | migliaio (477 kg) | no | tana 45 | 90 | venezia 90 |
| Wheat | staio (62 kg) | no | tana 0.3 | 0.85 | genova 0.9 |
| Malmsey | botte (500 kg) | no | candia 6 | 11 | londra 17 |
| Woollen cloth | pezza (30 kg) | no | londra 10.5 | 16 | tana 23 |
| Wool | sacco (165 kg) | no | valenza 28 | 55 | pisa 56 |
| Silver | marca (238.5 g) | yes | venezia 5.9 | 5.9 | tana 6.35 |
| Copper | migliaio (477 kg) | no | sluis 46 | 52 | alessandria 78 |
| Murano glass | cassa (50 kg) | no | venezia 15 | 15 | alessandria 24 |
| Dyes | cantaro (45 kg) | yes | alessandria 20 | 32 | londra 39 |
| Hides | balla (100 kg) | no | tana 5 | 10 | venezia 10 |


  Pepper rests on published prices: at Venice 40–55 ducats a *carica* from the 1440s to the 1470s,
  rarely above 55 before 1499, then 70 in 1499, 90 in 1500 and 130 in February 1501; at Alexandria
  about 35–45 (Lane 1968; Ashtor 1976). Silver rests on Arbel (2004). Ginger, cloves and nutmeg
  follow the ratios to pepper in Freedman (2005). The other goods are estimates within the ranges
  the research found, as each good's note in `goods.toml` says.

**For other games.** The `world/` files keep stable ids, so a Mediterranean corsair game can share
the map, ports, lanes and convoys. Every voyage's path is in `routes.toml`, and the engine's
`convoys` give each convoy's position on its lane. **Spices landed at Venice** are recorded by year
and good (`Game::landed`: quantity and price). At the end of a game the page also leaves them in
the browser's `localStorage` under `lemude.landings.v1`, as
`{"game": "mude", "start", "years", "landed": [{"year", "good", "qty", "price"}]}`, so an
apothecary's game (Spezieria, in Bologna) could stock its market with them.

## Balance: the simulator

`cargo run --release -p mude --bin mude-sim -- --games 20 --start 1450 --years 10` plays games
with computer houses only (4 Venetian, 2 Genoese) over many seeds. It prints the houses' standing
by city, the incanto (galleys offered and sold, prices, freight earned) and losses at sea.
`--margins` prints what each good earns on each voyage at the usual prices. Results with the
game's numbers:

**`mude-sim --games 20 --start 1450 --years 10`**

| City | Houses | Mean final standing (ducats) | Median | Mean honour | Games won |
|---|---|---|---|---|---|
| genova | 2 | 35537 (4.4x the start) | 37332 | 17.1 | 4 of 20 |
| venezia | 4 | 37173 (4.6x the start) | 37176 | 44.4 | 16 of 20 |

| Galleys of | Offered | Sold | Mean price paid | Freight a galley earned | Galleys lost |
|---|---|---|---|---|---|
| aiguesmortes | 290 | 97% | 229 | 1301 | 1.6% |
| alessandria | 697 | 68% | 620 | 2203 | 0.8% |
| barberia | 505 | 84% | -396 | 1189 | 1.7% |
| beirut | 798 | 63% | 359 | 1854 | 0.8% |
| fiandra | 814 | 72% | 302 | 2461 | 2.9% |
| romania | 822 | 65% | 133 | 1473 | 0.8% |

Ships lost a voyage: galleys 1.4% (2691 galley-voyages), private ships 6.9% (1844 voyages).
Insurance a game: premiums 23989, claims paid 15146 (63% of premiums). Freight earned by patroni 304612; bids paid to the state 30792.
Pepper at Venice, ducats a carica, each year: 52, 52, 52, 52, 53, 53, 52, 52, 52, 52.

**`mude-sim --games 20 --start 1450 --years 10 --ascending`**

| City | Houses | Mean final standing (ducats) | Median | Mean honour | Games won |
|---|---|---|---|---|---|
| genova | 2 | 34257 (4.3x the start) | 34262 | 17.2 | 0 of 20 |
| venezia | 4 | 45506 (5.7x the start) | 42385 | 51.4 | 20 of 20 |

| Galleys of | Offered | Sold | Mean price paid | Freight a galley earned | Galleys lost |
|---|---|---|---|---|---|
| aiguesmortes | 303 | 98% | 81 | 1320 | 0.0% |
| alessandria | 695 | 80% | 182 | 2214 | 0.4% |
| barberia | 505 | 94% | -882 | 1232 | 0.8% |
| beirut | 788 | 81% | 56 | 1858 | 0.5% |
| fiandra | 802 | 87% | 71 | 2468 | 1.4% |
| romania | 803 | 81% | -20 | 1481 | 1.2% |

Ships lost a voyage: galleys 0.8% (3211 galley-voyages), private ships 6.6% (1887 voyages).
Insurance a game: premiums 26256, claims paid 13651 (52% of premiums). Freight earned by patroni 356654; bids paid to the state -11074.
Pepper at Venice, ducats a carica, each year: 52, 52, 53, 53, 52, 52, 52, 52, 51, 51.

**`mude-sim --games 20 --start 1400 --years 20`**

| City | Houses | Mean final standing (ducats) | Median | Mean honour | Games won |
|---|---|---|---|---|---|
| genova | 2 | 60846 (7.6x the start) | 66338 | 44.6 | 5 of 20 |
| venezia | 4 | 56633 (7.1x the start) | 53180 | 79.8 | 15 of 20 |

| Galleys of | Offered | Sold | Mean price paid | Freight a galley earned | Galleys lost |
|---|---|---|---|---|---|
| aiguesmortes | 540 | 94% | 305 | 1365 | 1.3% |
| alessandria | 1400 | 70% | 718 | 2236 | 0.6% |
| beirut | 1616 | 58% | 449 | 1885 | 0.7% |
| fiandra | 1583 | 73% | 446 | 2529 | 1.9% |
| romania | 1608 | 51% | 213 | 1572 | 0.7% |

Ships lost a voyage: galleys 1.0% (4290 galley-voyages), private ships 7.1% (4190 voyages).
Insurance a game: premiums 70316, claims paid 46769 (67% of premiums). Freight earned by patroni 567467; bids paid to the state 98194.
Pepper at Venice, ducats a carica, each year: 53, 52, 51, 51, 51, 51, 53, 52, 52, 52, 53, 52, 53, 52, 53, 53, 52, 51, 52, 52.

**`mude-sim --games 20 --start 1490 --years 20`**

| City | Houses | Mean final standing (ducats) | Median | Mean honour | Games won |
|---|---|---|---|---|---|
| genova | 2 | 47579 (5.9x the start) | 49282 | 44.9 | 1 of 20 |
| venezia | 4 | 38235 (4.8x the start) | 25520 | 103.5 | 19 of 20 |

| Galleys of | Offered | Sold | Mean price paid | Freight a galley earned | Galleys lost |
|---|---|---|---|---|---|
| aiguesmortes | 578 | 93% | 155 | 1333 | 1.4% |
| alessandria | 1268 | 70% | 189 | 1795 | 0.3% |
| barberia | 983 | 86% | -451 | 1292 | 1.2% |
| beirut | 1586 | 66% | 107 | 1697 | 1.2% |
| fiandra | 1604 | 73% | 162 | 2471 | 3.0% |
| romania | 1365 | 66% | 56 | 259 | 0.8% |
| trafego | 1007 | 92% | -98 | 940 | 2.6% |

Ships lost a voyage: galleys 1.6% (6168 galley-voyages), private ships 6.5% (4059 voyages).
Insurance a game: premiums 70424, claims paid 44663 (63% of premiums). Freight earned by patroni 581618; bids paid to the state 6563.
Pepper at Venice, ducats a carica, each year: 52, 52, 52, 52, 53, 52, 52, 53, 56, 50, 51, 76, 49, 49, 50, 52, 53, 53, 49, 47.

What they show:

* **Venetian and Genoese houses end close.** In the 1450s Venetians gain more honour (galleys) and
  the Genoese about as much money (cheaper freight, riskier ships). From 1490 the Venetians' money
  falls behind, as the spice trade turns.
* **Galleys are almost never lost** (about 1% a galley-voyage), lone ships about 7% a voyage. This
  matches the period's premiums: about 3% against 10%.
* **Underwriters pay out** 50–65% of the premiums they take.
* **The ascending incanto** gives the state far less than sealed bids, because the winner pays only
  the runner-up's bid.

## Playing online

Online play is the other Lilienstern games' system. One player opens a room, friends join with its
code (or a `?join=CODE` link) and pick a house, and the computer plays the rest. Every command goes
through the room server in one order:

* `bid` (a galley at the incanto)
* `load` (goods out, or to bring back)
* `trade`
* `insure`
* `fattore`
* `charter`
* `answer` (an event's question)
* the end of a season

Every browser runs the same engine on them, and after each season they compare fingerprints of the
whole game; a browser that differs replays the log. Sealed bids are hidden by the page, not by the
server: every browser receives every command, as lockstep requires.

## Credits

The code is GPL-3.0-or-later. Type: IM Fell English (Igino Marini, SIL Open Font License,
`web/mude/fonts`). Map data: Natural Earth (public domain), Wikidata (CC0), Pleiades (CC BY 3.0).
The chart, the ships, the shields and the icon are drawn for the game. The houses are real
families of Venice and Genoa used as rival houses, not their history. Their shields are simplified
(a partition and two tinctures, and the Doria eagle).

### Main sources

* Frederic C. Lane, *Venice: A Maritime Republic* (1973); "Fleets and Fairs" (1966); "Pepper Prices
  Before Da Gama", *Journal of Economic History* 28 (1968); *Andrea Barbarigo, Merchant of Venice*
  (1944).
* Bernard Doumerc, ["Il dominio del mare"](https://www.treccani.it/enciclopedia/il-dominio-del-mare_(Storia-di-Venezia)/),
  *Storia di Venezia* IV (Treccani, 1996).
* Jean-Claude Hocquet, ["I meccanismi dei traffici"](https://www.treccani.it/enciclopedia/i-meccanismi-dei-traffici_(Storia-di-Venezia)/),
  *Storia di Venezia* III (Treccani, 1997).
* Doris Stöckly, *Le système de l'Incanto des galées du marché à Venise* (1995).
* Claire Judde de Larivière, *Naviguer, commercer, gouverner* (2008).
* Evgenia Anichenko, ["Pro Honore et Commercio Nostris"](https://hrcak.srce.hr/file/34952),
  *Povijesni prilozi* 26 (2004): the instructions to the Beirut galleys of 1492.
* Eliyahu Ashtor, *Levant Trade in the Later Middle Ages* (1983);
  ["Spice Prices in the Near East in the 15th Century"](https://www.cambridge.org/core/journals/journal-of-the-royal-asiatic-society/article/spice-prices-in-the-near-east-in-the-15th-century/91D05F45BE0AF9F1D3AAB50EAE3D449E),
  *JRAS* (1976).
* Benjamin Arbel, ["The Last Decades of Venice's Trade with the Mamluks"](https://doi.org/10.6082/M1BG2M39),
  *Mamluk Studies Review* 8 (2004).
* Giovanni Ceccarelli, ["The Price for Risk-Taking"](https://www.jehps.net/Juin2007/Ceccarelli_Risk.pdf),
  *JEHPS* 3 (2007).
* Karin Nehlsen-von Stryk, *L'assicurazione marittima a Venezia nel XV secolo* (1988; not consulted).
* Hannah Barker, *That Most Precious Merchandise* (2019).
