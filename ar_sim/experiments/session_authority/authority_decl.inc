   // Isolated authority experiment. Candidate 1 belongs to A, candidate 2 to B.
   // No control operation in this experiment is allowed to change the traffic roster.
   static constexpr int REQ = 8, VOTE = 9, NOTICE = 10;
   static constexpr SimTime cut = 1500 * 9000LL, heal = 3500 * 9000LL;
   int scenario = -1, arm = 0, writer = -1, quorum = 0, nreq = 0, seq = 0;
   int proposer[3]{}, ballot[64]{}, learned[64]{}, publisher[3]{};
   int tx[3]{}, staleDrops = 0, blocked = 0, both = 0;
   SimTime requested = 0, decided[3]{}, seen[64]{}, repeatAt[3]{}, announce[3]{};
   std::set<int> yes[3];
   std::deque<std::pair<int,int>> waiting[64];
   std::deque<std::pair<SimTime,int>> ledger[64];
   int recent[64]{}, peakAdmin = 0, cost = 0, beforeHeal = 0;
   int shift = 0, rotation = 0;
   int physical(int logical) const;
   int logical(int physicalId) const;
   bool sideA(int id) const;
   bool elector(int id) const;
   void initTrial();
   void emitPending(Node& node);
   void receiveAdmin(int id, int kind, int choice, int source);
   void commit(int id, int choice);
   void enqueueAdmin(int id, int kind, int choice);
   void accountAdmin(const Frame& frame);
   double pairedDraw(const Frame& frame) const;
   void reportTrial();
