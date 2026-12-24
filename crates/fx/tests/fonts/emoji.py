# A font of our own with two coloured glyphs, a smiley and a flag made of two letters, for tests.
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.colorLib.builder import buildCOLR, buildCPAL
def rect(x0,y0,x1,y1):
    p=TTGlyphPen(None); p.moveTo((x0,y0)); p.lineTo((x0,y1)); p.lineTo((x1,y1)); p.lineTo((x1,y0)); p.closePath(); return p.glyph()
empty=TTGlyphPen(None).glyph()
order=['.notdef','space','face','flag','a','b','base','left','right']
fb=FontBuilder(1000,isTTF=True); fb.setupGlyphOrder(order)
fb.setupCharacterMap({0x20:'space',0x1F600:'face',0x1F1F1:'a',0x1F1F0:'b'})
g={'.notdef':rect(100,0,500,700),'space':empty,'face':rect(0,-100,1000,900),'flag':rect(0,-100,1000,900),'a':rect(0,0,900,800),'b':rect(0,0,900,800),
 'base':rect(0,-100,1000,900),'left':rect(0,-100,500,900),'right':rect(500,-100,1000,900)}
fb.setupGlyf(g)
fb.setupHorizontalMetrics({n:(1100 if n!='space' else 300,getattr(g[n],'xMin',0) if n!='space' else 0) for n in order})
fb.setupHorizontalHeader(ascent=900,descent=-200)
fb.setupNameTable({'familyName':'Reframe Test Emoji','styleName':'Regular','psName':'ReframeTestEmoji-Regular','copyright':'Made for the tests of reframe. CC0-1.0'})
fb.setupOS2(sTypoAscender=900,sTypoDescender=-200,usWinAscent=900,usWinDescent=200); fb.setupPost()
fb.addOpenTypeFeatures('feature ccmp { sub a b by flag; } ccmp;')
fb.font['COLR']=buildCOLR({'face':[('left',0),('right',1)],'flag':[('left',2),('right',3)]},version=0)
fb.font['CPAL']=buildCPAL([[(1,0.8,0,1),(1,0.2,0,1),(0,0.5,0.2,1),(0.1,0.2,0.9,1)]])
fb.save('emoji.ttf')
