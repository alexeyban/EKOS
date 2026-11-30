EKOS now writes its knowledge ledger as an RDF 1.1 dataset, and answers SPARQL over it.

If you run a triple store (Jena, GraphDB, Stardog, Neptune, Oxigraph), you can load what EKOS compiled from your schemas, code and pipelines and query it there. If you don't, ekos sparql answers the query without one.

The part that took the most thought: a hypothesis must not become a triple.

EKOS proposes things — "these two tables look like the same entity", "status 'L' probably means locked" — and each waits for a person. A lazy export would write the first as owl:sameAs, and a reasoner would merge the two tables. So:
• what is pending review is a node in its own graph, never a plain edge, and only written when asked for
• a rejected item is not written
• a confirmed match is ekosr:SameAs, never owl:sameAs
• evidence travels with every fact: PROV-O links to the file, line and source fragment

Checked by software we did not write. EKOS writes with Oxigraph's serializers; CI reads the files back with Apache Jena, loads them into TDB2, counts each graph in SPARQL against what the export states, and runs eleven queries in both engines to compare the rows.

Numbers, from real runs:
• LedgerSMB: 372,646 quads, valid in Jena, counts as stated
• iDempiere (156,487 objects): 5.16 million quads, 881 MB of N-Quads, 2 min 20 s
• SPARQL on that ledger through the MCP server: 139 s for the first query (it builds the store), 0.01–0.17 s for the next ones
• "which tables reach c_bpartner through any chain of foreign keys?" — 630, in 0.02 s

What it is not: no OWL, no reasoning, not a triple store (the SPARQL engine is Oxigraph's), no import of RDF as facts. It reads SKOS labels from your vocabulary to suggest mappings, and the suggestions stay suggestions.

N-Quads, TriG, JSON-LD, Turtle. For agents: MCP tools ekos_sparql and ekos_rdf_export. In Python: kb.rdf(). In the web console: a SPARQL page.

Guide: https://ekos.dev/docs/usage/rdf.html
Vocabulary: https://ekos.dev/ns
Open source (MIT): https://github.com/alexeyban/EKOS

#RDF #SPARQL #KnowledgeGraph #SemanticWeb #DataEngineering #MCP
