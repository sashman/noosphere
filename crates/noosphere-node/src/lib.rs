//! The node: holds presence, routes envelopes and keeps a queue of held
//! messages per participant. Storage and the relevance check sit behind
//! traits so that each environment can supply its own.
