# Not an example: a draw passes a uniform slot of the right type that its
# pipeline was not declared with. `roc check` must fail at the top-level Ok
# destructure.
app [game] { pf: platform "../../platform/main.roc" }

import pf.Game
import pf.GraphSet
import pf.RasterState
import pf.RenderGraph
import pf.ResourcePlanner
import pf.ShaderReflection exposing [Float4x4]

import Generated/BasicTriangle

game : Game
game = Game.new({ init!, graphs, draw })

init! : {} => Game.Init
init! = |_| Game.Init.titled("invalid uniform slot")

draw = |_frame| graphs.draw(zero)

vertex = { position: { x: 0.0, y: 0.0, z: 0.0 }, color: { x: 0.0, y: 0.0, z: 0.0 } }

Ok(graphs) = {
	var $planner = ResourcePlanner.empty
	($planner, vertices) = $planner.singleton_buffer(
		"vertices",
		BasicTriangle.Vertex.packer,
		[vertex, vertex, vertex],
	)
	($planner, indices) = $planner.index_buffer("indices", [0, 1, 2], 3)
	($planner, params_a) = $planner.uniform_buffer("first", BasicTriangle.params)
	($planner, params_b) = $planner.uniform_buffer("second", BasicTriangle.params)
	($planner, pipe_a) = $planner.graphics_pipeline(
		{ name: "first_pipe", shader: BasicTriangle.shader, uniform: params_a, raster: RasterState.default },
	)
	node = RenderGraph.draw_indexed(pipe_a, indices, params_b, { vertices: vertices.addr() })

	RenderGraph.new($planner, node).map_ok(GraphSet.single)
}

zero : BasicTriangle.TriangleParamsData
zero = {
	matrix : Float4x4
	matrix = {
		row_0: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
		row_1: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
		row_2: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
		row_3: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
	}

	{ mvp: { model: matrix, view: matrix, proj: matrix } }
}
