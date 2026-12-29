Creator "yFiles"
Version "2.17"
graph
[
	directed 1
	node
	[
		id 0
		label "A &amp; B"
		graphics
		[
			x 50.0
			y 30.0
			w 80.0
			h 30.0
			type "ellipse"
			fill "#FFCC00"
			outline "#000000"
		]
		LabelGraphics
		[
			text "A &amp; B"
			fontSize 12
		]
	]
	node [ id 1 label "C" graphics [ x 200 y 130 w 40 h 40 type "rectangle" fill "#99CCFF" ] ]
	node [ id 2 label "no place" ]
	edge
	[
		source 0
		target 1
		label "ab"
		graphics
		[
			fill "#FF0000"
			targetArrow "standard"
			Line
			[
				point [ x 50 y 30 ]
				point [ x 50 y 130 ]
				point [ x 200 y 130 ]
			]
		]
	]
	edge [ source 1 target 2 ]
]
