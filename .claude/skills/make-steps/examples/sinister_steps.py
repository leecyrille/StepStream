"""Hard and Challenge of "Sinister Steps" (StepStream Song Pack), written with this skill. The audio comes with the game's download.

python3 sinister_steps.py OUT.ssc

The song's own ideas: creeping (the same arrow twice, then a step away), a down-up-down shuffle where the hats double, and stomps, twice on one pair of arrows, then a run.
"""
import os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'scripts'))
from compose import new, rows

SECTIONS = [(0, 'Intro'), (4, 'Hit'), (8, 'Groove'), (12, 'Riff'), (16, 'Drop'), (28, 'Heartbeat'), (32, 'Slam'), (36, 'Stomp'), (40, 'Climb'), (44, 'Finale'), (52, 'Last stand')]
PINS = [(0, .0856), (8, 3.769), (16, 7.454), (40, 18.490), (64, 29.507), (88, 40.506), (104, 47.834), (176, 80.803), (232, 106.429)]
HEAD = [('TITLE', 'Sinister Steps'), ('ARTIST', 'PactoTech'), ('CREDIT', 'PactoTech. Made with Suno.'), ('MUSIC', 'sinister-steps.ogg'), ('STEPSTREAMLYRICS', 'NO')]

HARD = '''
# Intro: a slow walk that wakes up
.... .... .... .... | L... .... D... U... | R... R... U... D... | L.D. U.R. L.D. U...
# Hit: one landing, let it ring, then the bass walks
[lr]6... .... D... U... | L... L.D. U.R. U... | R.D. U.D. R... U... | R.U. D.U. DUD. [DU]...
# Groove: creeping, and the hats roll at bar 11
L... L.D. U.R. U... | R... R.D. U.L. U... | L.U. D.U. L.D. U.R. | L.D. U.D. LDU. [DR]...
# Riff: one phrase and its mirror, answered by a jump
L... L.D. U.D. U.R. | L.U. D.U. D... [DU]... | R... R.U. D.U. D.L. | R.D. U... [LR]... D.U.
# Drop: a jump where the clap lands, the shuffle where the hats double
[LR]... U.D. U.D. L.D. | L... [DR]... L.D. U.R. | L.U. D.U. DUD. U... | L... [DU]... L.U. D.R.
# Drop, second round
L.D. L.U. D... [DR]... | L.D. U.D. L.U. D... | R... [DU]... R.D. U.L. | R.U. D.U. RDR. U...
# Drop, wider, then home
[LR]... D.U. D.U. R.U. | R... [LU]... R.U. D.L. | R.D. U.D. UDU. L... | R.U. D.L. [LR]... D...
# Heartbeat: the synth ripples, one foot holds
l6.D. ..U. D... R... | r6... .... U... D.L. | R.D. U.D. R.D. U... | L.U. D.U. L.U. DUD.
# Slam: two landings, then a run
[LR]... [LR]... U.D. U.D. | L.U. L.U. [DU]... L.U. | [LR]... [LR]... D.U. D.U. | L.D. L... [lr]6... ....
# Stomp: twice on one pair
D... D... L.D. U.R. | U... U... R.U. D.L. | [DR]... [DR]... R.U. D.U. | R.D. U.D. RDR. U...
# Climb: the riff, one step higher each time
R.U. D.U. R... [DR]... | L.U. D.U. L.D. U.R. | L.D. U.D. U... [UR]... | R.D. U.D. UDU. ....
# Finale
L... [LU]... D.U. D.R. | L.U. [DU]... L.D. U.R. | [LD]... U.D. R.U. D.L. | R.U. [LR]... DUD. U...
# Finale, last round
L.D. [DU]... L.U. D.U. | L.U. [DR]... L.U. D.R. | L.U. D.U. LDL. D... | [LR]... [DU]... [LR]... D...
# Last stand: only the bass is left, then the snare rolls
l6... .... R... D... | R... R... U.D. U... | R.U. D.U. D... D... | L... .... .LDU R...
# End
[lr]8... .... .... ....
'''

CHALLENGE = '''
# Intro: a slow walk that wakes up
.... .... .... .... | L... L... D... U.R. | L... L... D.U. R... | L.D. U.R. L.D. LDU.
# Hit: one landing, let it ring, then the bass walks
[lr]6... .... D... U... | L.D. L.U. L.D. U.D. | L.U. D.R. D.U. L... | R.L. D.U. DUD. [DU]...
# Groove: creeping, and the hats roll at bar 11
L.U. L.D. U... R.U. | R.D. R.D. U... L.U. | L.D. U.D. U.R. D.U. | L... [DR]... DUDU LDUR
# Riff: one phrase and its mirror, answered by a jump
L.D. L.U. D.R. DUD. | R.U. R.U. D... [DU]... | R.U. R.D. U.L. UDU. | LDL. D... [LR]... R.U.
# Drop: a jump where the clap lands, the shuffle where the hats double
[LR]... U.D. R.U. DUD. | L.D. [DR]... L.D. U.R. | LUL. DUD. L.U. DUD. | R.U. [LU]... R.U. D.U.
# Drop, second round
R.D. R.U. DUD. [UR]... | L.D. L.U. DUD. [LU]... | RDR. UDU. R.D. UDU. | L.D. [DR]... LDUR LDU.
# Drop, wider, then home
[LR]... D.U. L.D. UDU. | R.U. [LU]... R.U. D.L. | R.D. U.D. RDR. UDU. | R.D. R.D. [LR]... D.U.
# Heartbeat: the synth ripples, one foot holds
l6.D. ..U. D... R.U. | r6.U. ..D. U.D. L... | R.D. U.D. R.D. U.D. | R.U. D.U. R.U. DUD.
# Slam: two landings, then a run
[LR]... [LR]... U.D. UDU. | R.U. R.U. [DU]... R.U. | [LR]... [LR]... D.U. DUDU | R.D. R... [lr]6... ....
# Stomp: twice on one pair
D... D... LDLD U.R. | U... U... RURU D.L. | [DR]... [DR]... RDRD U.D. | R.U. R... LDUR DUD.
# Climb: the riff, one step higher each time
R.U. D.U. RDR. [DR]... | L.D. U.D. LDU. D.U. | RUR. DUD. R... [UR]... | L.U. D.U. LUD. U.D.
# Finale
RUR. [LU]... R.U. DUD. | L.D. [DR]... L.D. UDU. | R.D. [DU]... R.D. R.U. | R.U. [LR]... DUDU D.U.
# Finale, last round
LDL. [DR]... L.U. DUD. | R.U. [LU]... R.D. UDU. | L.D. U.D. LDL. UDU. | [LR]... [DU]... [LR]... D...
# Last stand: only the bass is left, then the snare rolls
l6... .... R... R... | L... L... D... U.R. | L.D. U.D. L... L... | R... .... .LDU RDU.
# End
[lr]8... .... .... ....
'''

if __name__ == '__main__': new(sys.argv[1], HEAD, PINS, SECTIONS, [('Hard', 8, rows(HARD)), ('Challenge', 9, rows(CHALLENGE))])
