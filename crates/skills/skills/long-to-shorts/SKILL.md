---
name: long-to-shorts
description: 'Finds the parts of a long recording that work as short videos of their own, such as a podcast, a stream, a talk or a lesson. Use for "make shorts from this" and "find the best parts".'
license: MPL-2.0
metadata:
  from: reframe
---

# From long to short

A part works when someone who knows nothing about the rest understands it and feels that it is complete.

1. **Candidates.** `smart_edit` `find_shorts` proposes parts and changes nothing. Then read the whole `get_transcript` of the file yourself; numbers do not notice a good story.
2. **Judge each one**, and keep it only with four yeses:
   - The first sentence works without what came before. No "as I said", no "he" without a name.
   - There is one point, and it is reached.
   - Something is at stake: a surprise, a conflict, a number, a useful trick, a laugh.
   - It ends. The last sentence is an answer or a punch line, not half a thought.
3. **Repair the start and the end** by moving them to the start and end of a sentence. A name that is missing can go into a title.
4. **Tell the user** what you found before you build many: for each part its time, its first sentence and why it works. Say how sure you are. Three good ones are better than ten.
5. **Build** the chosen one. A project holds one video: keep that part, remove the rest with `remove_range` from the end to the start, and go on with the skill `short-form`. For more than one, send a drafter for each part if you have such helpers: every one works in its own draft, and `draft` with `keep` makes a project of each that is good.

**Check:** read the transcript of the result as a stranger. If you need the context to understand it, it is not ready.
