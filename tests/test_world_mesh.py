import base64
import io
import json
import struct
import unittest
from zipfile import ZipFile

import numpy as np

from studio.dcc import export_terrain
from studio.settlement_mesh import Ground, features
from studio.world_mesh import browser_mesh, mineral_features, surface_vertices


def encode(values):
    return base64.b64encode(np.asarray(values,dtype="<f4").tobytes()).decode("ascii")


class WorldFeatureMeshes(unittest.TestCase):
    def setUp(self):
        # A metre origin large enough that world-space float32 would lose fine detail.
        self.ox,self.oz=6_000_000.,-3_000_000.
        self.survey=dict(width=7,height=7,pitch=4.,origin=[self.ox,self.oz],
                         elevation=encode(np.full(49,4.)),cover=base64.b64encode(bytes([1,0,0,0])*49).decode())
        self.house=dict(id="S1/roof",centre_id="S1",kind="cottage",x=self.ox+13,z=self.oz+14,
                        base_m=4.,width_m=5.,length_m=10.,height_m=6.,bearing=90.,stage=2,damage=0.)
        self.survey["settlements"]=dict(centres=[dict(id="S1",kind="town",x=self.ox+12,z=self.oz+12)],
                                        structures=[self.house],routes=[])

    def test_orbit_preserves_parent_column_lips_after_real_grading(self):
        levels = np.zeros((7, 7))
        levels[:, 3:] = 2.
        self.survey["elevation"] = encode(levels)
        at = self.ox + 12.01, self.oz + 14
        for reports in ("budgets", "strokes_applied"):
            record = {"structures_started": 1, "moved_m3": 0.}
            self.survey[reports] = [record]
            self.assertAlmostEqual(Ground(self.survey, "orbit")(*at), 1.005)
            record["moved_m3"] = 2.
            self.assertEqual(Ground(self.survey, "orbit")(*at), 2.)
            self.assertEqual(Ground(self.survey, "orbit")(at[0] - .02, at[1]), 0.)
            del self.survey[reports]

    def test_building_lifecycle_bearing_and_damage(self):
        positions=[]
        for stage in range(3):
            self.house["stage"]=stage
            [(record,translation,vertices)]=features(self.survey)
            self.assertEqual(translation,(self.house["x"],4.,self.house["z"]))
            self.assertTrue(np.allclose(np.linalg.norm(vertices[:,3:6],axis=1),1))
            positions.append(vertices)
        base,frame,roof=positions
        self.assertLess(float(base[:,1].max()),.6)
        self.assertGreater(float(frame[:,1].max()),5.8)
        self.assertGreater(len(roof),len(frame))
        self.assertGreater(np.ptp(roof[:,0]),1.75*np.ptp(roof[:,2]))
        self.house["damage"]=1.
        [(_,_,ruin)]=features(self.survey)
        self.assertLess(len(ruin),len(frame))
        self.assertTrue(np.array_equal(ruin,next(features(self.survey))[2]))

    def test_deck_piles_reach_subcell_bed_and_bridge_keeps_its_walking_height(self):
        self.survey["elevation"]=encode(np.full(49,-3.))
        self.survey["terrain_detail"]=encode([24,0,0,4,4,-10,0])
        self.assertEqual(Ground(self.survey)(self.ox+14,self.oz+14),-10)
        self.house.update(kind="pier",width_m=3.,length_m=10.,height_m=.4,base_m=1.,bearing=0.)
        route=dict(id="cross",centre_id="S1",kind="bridge",stage=2,damage=0.,width_m=3.,
                   points=[[self.ox+4,2.,self.oz+14],[self.ox+24,2.,self.oz+14]])
        self.survey["settlements"]["routes"]=[route]
        [(_,origin,bridge),(_,deck_origin,pier)]=features(self.survey)
        self.assertEqual(origin[1],2.)
        self.assertGreater(np.count_nonzero(bridge[:,1]==0),0)
        self.assertLess(float(bridge[:,1].min())+origin[1],-3.)
        self.assertLess(float(pier[:,1].min())+deck_origin[1],-10.)
        self.assertGreater(float(pier[:,1].max()),self.house["height_m"])

    def test_registered_gltf_matches_orbit_and_preserves_feature_identity(self):
        ox,oz=self.ox,self.oz
        self.survey["minerals"]=dict(triangles=[[[ox+7,4.125,oz+8],[ox+7.125,5.,oz+8],[ox+7,4.,oz+9],"quartz"]])
        complete=browser_mesh(self.survey)
        self.assertTrue(np.isfinite(complete).all())
        with ZipFile(io.BytesIO(export_terrain(self.survey,["stone"]))) as export:
            manifest=json.loads(export.read("manifest.json"))
            start=0
            for category in ("settlements","minerals"):
                packet=export.read(manifest[category]["file"])
                size=struct.unpack_from("<I",packet,12)[0]
                doc=json.loads(packet[20:20+size])
                node,root=doc["nodes"]
                v_view,i_view=doc["bufferViews"][:2]
                buf=packet[28+size:]
                verts=np.frombuffer(buf,"<f4",count=v_view["byteLength"]//4,offset=v_view["byteOffset"]).reshape(-1,9)
                indices=np.frombuffer(buf,"<u4",count=i_view["byteLength"]//4,offset=i_view["byteOffset"])
                data=verts[indices]
                self.assertEqual(root["translation"],[ox,0,oz])
                self.assertEqual(node["extras"]["iwg_id"],self.house["id"] if category=="settlements" else "quartz")
                if category=="settlements":
                    self.assertEqual(node["extras"]["stage"],2)
                    self.assertEqual(node["extras"]["centre_id"],"S1")
                local=np.asarray(node["translation"])-[14,0,14]
                np.testing.assert_allclose(complete[start:start+len(data),:3],data[:,:3]+local,atol=2e-6)
                start+=len(data)
            self.assertEqual(start,len(complete))
        [(_,_,quartz)]=mineral_features(self.survey)
        self.assertAlmostEqual(float(np.ptp(quartz[:,0])),.125)
        with ZipFile(io.BytesIO(export_terrain(self.survey,["stone"],cave_geometry=False))) as export:
            self.assertNotIn("settlements.glb",export.namelist())
            self.assertNotIn("minerals.glb",export.namelist())

    def test_native_boat_beam_draft_and_mast_follow_the_waterline(self):
        for kind,beam,length,height,draft in (("fishing_boat",2.8,8.5,5.2,.65),
                                               ("cargo_boat",4.2,13.,8.2,1.15)):
            self.house.update(kind=kind,width_m=beam,length_m=length,height_m=height,
                              base_m=1.75,stage=2,damage=0.,bearing=0.)
            [(_,origin,rigged)]=features(self.survey)
            self.assertEqual(origin[1],1.75)
            self.assertAlmostEqual(float(rigged[:,1].min()),-draft,delta=.12)
            self.assertAlmostEqual(float(rigged[:,1].max()),height,delta=.12)
            self.assertAlmostEqual(float(np.ptp(rigged[:,0])),beam,delta=.2)
            self.assertAlmostEqual(float(np.ptp(rigged[:,2])),length,delta=.2)
            self.house["damage"]=1.
            [(_,_,wreck)]=features(self.survey)
            self.assertLess(float(wreck[:,1].max()),.6*height)
            self.assertLess(len(wreck),len(rigged))

    def test_exact_crop_and_assigned_berth_survive_export(self):
        vessel=dict(self.house,kind="fishing_boat",id="boat",width_m=2.8,length_m=8.5,
                    height_m=5.2,x=self.ox+20,z=self.oz+7,base_m=0.)
        self.house.update(kind="pier",width_m=3.,length_m=12.,height_m=.4,bearing=0.)
        berth=dict(pier_id=self.house["id"],vessel_id="boat",navigable=True,draft_m=.65,
                   depth_m=1.8,approach=[[self.ox+20,self.oz+7],[self.ox+20,self.oz+30]])
        self.survey["settlements"].update(structures=[self.house,vessel],berths=[berth])
        clipped=surface_vertices(self.survey,(self.ox+14,0,self.oz+14),bounds=(-2,-3,3,4))
        self.assertTrue(len(clipped))
        self.assertGreaterEqual(clipped[:,0].min(),-2)
        self.assertLessEqual(clipped[:,0].max(),3)
        self.assertGreaterEqual(clipped[:,2].min(),-3)
        self.assertLessEqual(clipped[:,2].max(),4)
        with ZipFile(io.BytesIO(export_terrain(self.survey,["stone"]))) as export:
            manifest=json.loads(export.read("manifest.json"))
            self.assertEqual(manifest["settlements"]["berths"],[berth])
            packet=export.read("settlements.glb")
            size=struct.unpack_from("<I",packet,12)[0]
            boats=[n["extras"] for n in json.loads(packet[20:20+size])["nodes"] if n.get("extras",{}).get("iwg_id")=="boat"]
            self.assertEqual(boats[0]["pier_id"],self.house["id"])
            self.assertEqual(boats[0]["draft_m"],.65)

    def test_sloping_road_retains_clearance_across_displays_and_is_buried_by_deposition(self):
        altitudes=np.tile(np.arange(7,dtype=float)*1.8+3,(7,1))
        route=dict(id="lane",centre_id="S1",kind="road",width_m=2.8,stage=2,damage=0.,
                   points=[[self.ox+x,altitudes[0,int(x//4)]+.12,self.oz+z]
                           for x,z in ((3.,6.),(7.,8.),(11.,10.),(15.,12.),(19.,14.),(23.,16.))])
        self.survey["settlements"].update(structures=[],routes=[route])
        for deposit in (0.,2.):
            self.survey["elevation"]=encode(altitudes+deposit)
            for mode in ("plate","orbit","native"):
                ground=Ground(self.survey,mode)
                [(_,origin,vertices)]=features(self.survey,ground_mode=mode)
                # The centre of each triangle is on its target relief (or the
                # exact column roof in DCC). Test both edges across the slope.
                centers=vertices[:,:3].astype(float).reshape(-1,3,3).mean(axis=1)+origin
                clearances=[y-ground(x,z) for x,y,z in centers]
                np.testing.assert_allclose(clearances,.12-deposit,atol=2e-6)
            cropped=surface_vertices(self.survey,(self.ox+14,0,self.oz+14),
                                     bounds=(-2,-5,2,5),ground_mode="plate")
            self.assertTrue(len(cropped))
            self.assertLessEqual(np.abs(cropped[:,0]).max(),2.)

    def test_surveyed_road_waits_for_its_bed_and_loses_the_scoured_section(self):
        x=np.arange(7)*4.+2
        terrain=np.tile(4.+(x-8)*.05,(7,1))
        terrain[2::2] += .035
        self.survey["elevation"]=encode(terrain)
        route=dict(id="cut",centre_id="S1",kind="road",width_m=5.,stage=0,damage=0.,
                   points=[[self.ox+8,4.12,self.oz+14],[self.ox+20,4.72,self.oz+14]],
                   grading=dict(ready=False))
        self.survey["settlements"].update(structures=[],routes=[route])
        self.assertFalse(list(features(self.survey)))
        route["grading"]["worked_length_m"]=6.
        [(_,_,stakes)]=features(self.survey)
        np.testing.assert_allclose((stakes[:,0].min(),stakes[:,0].max()),(5.93,6.07),atol=1.e-6)
        self.assertAlmostEqual(np.ptp(stakes[:,2]),route["width_m"]+.14,places=4)
        route["grading"]["ready"]=True
        route["stage"]=2
        for mode in ("native","orbit","plate"):
            [(_,origin,skin)]=features(self.survey,ground_mode=mode)
            vertices=skin[:,:3].astype(float)+origin
            np.testing.assert_allclose(vertices[:,1],4.12+.05*(vertices[:,0]-self.ox-8),atol=1.e-6)
            self.assertAlmostEqual(np.ptp(vertices[:,2]),route["width_m"])
        # A deposit buries the historic grade on one side of a washout.
        terrain[:,2]+=2
        terrain[:,3]-=2
        self.survey["elevation"]=encode(terrain)
        [(_,origin,skin)]=features(self.survey)
        triangles=skin[:,:3].astype(float).reshape(-1,3,3)+origin
        across=triangles[:,:,0]-self.ox
        self.assertTrue(np.all((across.max(axis=1)<=12.) | (across.min(axis=1)>=16.)))
        self.assertAlmostEqual(across.min(),8.)
        self.assertAlmostEqual(across.max(),20.)
        np.testing.assert_allclose(triangles[:,:,1],4.12+.05*(across-8),atol=1.e-6)

    def test_junction_keeps_one_course_of_pavement(self):
        x,z=self.ox+14,self.oz+14
        west_east=dict(id="main",centre_id="S1",kind="road",width_m=4.,stage=2,damage=0.,
                       points=[[x-8,4.12,z],[x+8,4.12,z]],grading=dict(ready=True))
        south_north=dict(west_east,id="branch",points=[[x,4.12,z-8],[x,4.12,z+8]])
        self.survey["settlements"].update(structures=[],routes=[west_east,south_north])
        areas=[]
        for _,origin,vertices in features(self.survey):
            triangles=vertices[:,:3].astype(float).reshape(-1,3,3)+origin
            a,b,c=triangles.transpose(1,0,2)
            areas.append(sum(abs(np.cross(b-a,c-a)[:,1]))*.5)
        np.testing.assert_allclose(areas,[64.,48.],atol=1.e-5)

    def test_rotated_crop_rows_end_at_the_subcell_bench_face(self):
        land=np.full((7,7),4.)
        land[:,4:]=6.
        self.survey.update(elevation=encode(land),terrain_detail=encode([
            (row*7+3,1.5,0,4,4,6,0) for row in range(7)]))
        self.house.update(kind="field",width_m=8.,length_m=12.,height_m=.7,bearing=27.)
        [(_,origin,rows)]=features(self.survey)
        triangles=rows[:,:3].astype(float).reshape(-1,3,3)+origin
        x=triangles[:,:,0]-self.ox
        self.assertFalse(np.any((x.min(axis=1)<13.5-1e-5)&(x.max(axis=1)>13.5+1e-5)))
        # Both ends of the rotated footprint survive the clip. The row ridges
        # keep their clearance right up to each lip on either side of the riser.
        for high,level in ((False,4.),(True,6.)):
            part=triangles[(x.mean(axis=1)>13.5)==high]
            edge=part[np.isclose(part[:,:,0]-self.ox,13.5,atol=1e-5)]
            self.assertTrue(len(edge))
            self.assertGreaterEqual(edge[:,1].min(),level)
            self.assertLess(edge[:,1].max(),level+.7)
        angle=np.radians(27.)
        across=rows[:,0]*np.cos(angle)+rows[:,2]*np.sin(angle)
        along=-rows[:,0]*np.sin(angle)+rows[:,2]*np.cos(angle)
        np.testing.assert_allclose([across.min(),across.max(),along.min(),along.max()],[-4,4,-6,6],atol=1e-5)

    def test_refuge_and_passage_use_gallery_floor_under_the_rock_roof(self):
        self.survey["elevation"]=encode(np.full(49,16.))
        self.house.update(kind="refuge",base_m=1.,height_m=2.4,width_m=3.,length_m=4.,
                          bearing=15.,stage=2,damage=0.)
        path=dict(kind="cave_path",id="S1/passage",centre_id="S1",width_m=1.2,stage=2,damage=0.,
                  points=[[self.ox+4,2.,self.oz+14],[self.ox+14,1.08,self.oz+14]])
        self.survey["settlements"]["routes"]=[path]
        for mode in ("native","plate","orbit"):
            [(_,floor,trail),(_,base,shelter)]=features(self.survey,ground_mode=mode)
            self.assertAlmostEqual(float(trail[:,1].min())+floor[1],1.08,places=5)
            self.assertEqual(base[1],1.)
            self.assertGreater(float(shelter[:,1].max()),2.)
            self.assertLess(float(shelter[:,1].max()),2.45)
            self.assertLess(float(shelter[:,1].max())+base[1],16.)
        self.house["stage"]=0
        foundation=list(features(self.survey))[-1][2]
        self.assertLess(float(foundation[:,1].max()),.4)
