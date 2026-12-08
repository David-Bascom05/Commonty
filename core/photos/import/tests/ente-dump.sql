-- a made-up dump in the shape of Ente's, sealed with libsodium (PyNaCl); master key: 32 bytes of 9
COPY public.collections (collection_id, owner_id, encrypted_key, key_decryption_nonce, name, type, attributes, updation_time, is_deleted, encrypted_name, name_decryption_nonce, magic_metadata, pub_magic_metadata, app) FROM stdin;
101	1000000000000001	obrbos5nf5NXENbi0r9lwoW4q/I+cqDrhIutx7HLnhSXR57bpzAxYcNzDon4LA64	ZWVlZWVlZWVlZWVlZWVlZWVlZWVlZWVl	\N	album	{}	0	f	oVTDF5wJwXSHlVQeYq8GkM5imKbg+bgd5bZU	ZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZm	\N	\N	photos
102	1000000000000001	U9YhTq/j6XXxy8NtSFzKIOYm2ksFbGkFUVrO+5Hw+rtU264eQI7uHYvIKkm9QUm3	ZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZm	\N	favorites	{}	0	f	qTiBlnBDJVek2xEkjZIIH6eyjcCiv0eB5g==	Z2dnZ2dnZ2dnZ2dnZ2dnZ2dnZ2dnZ2dn	\N	\N	photos
103	1000000000000001	BWh037f5STrN1DkxrOvRrYaQsOqXw8U2ja73Bnb/SuDWnuJ6AvBAzMaj7vMudKTm	Z2dnZ2dnZ2dnZ2dnZ2dnZ2dnZ2dnZ2dn	\N	album	{}	0	t	untaMFcNo75aZLIFg9PXJ8O4fNU+dDmrUno=	aGhoaGhoaGhoaGhoaGhoaGhoaGhoaGho	\N	\N	photos
104	2000000000000002	2YyS2kYFlqGEYtW+9a49sgMPejRw8tMSHn16JTYeIMP3VDL/HjWFdCWhIwx1FTqH	aGhoaGhoaGhoaGhoaGhoaGhoaGhoaGho	\N	album	{}	0	f	JU9sUDnulPIc0KgCp2Ch61UDSlSCskamf7jPaQ==	aWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlp	\N	\N	photos
\.
COPY public.files (file_id, owner_id, file_decryption_header, thumbnail_decryption_header, metadata_decryption_header, encrypted_metadata, updation_time, magic_metadata, pub_magic_metadata, info) FROM stdin;
5001	1000000000000001	AAAA	AAAA	BSdAKdzbRt2NoVkkXfx4x7svXhRfHIX9	aIpIrJRNQRajo7F6tp+nr86HJiOrHJqO9qwC5kcs//8V1zOD56+mdVUKXjFToDdJSah4LMcCbgZiBaqCAAWbx3WrfA0RPj6ID2ywHWE/0OS0jYmoVYphGy/mz6DvmlX1bJHffNqA7MBSl+rdaa3L8CIYRRwckKTKJAIIPRIe+a4A8KV1kDhF1plfTYnEzVmNEYRph0IA2XTbYZFsjRUc1MuAzG2oiDY=	0	\N	{"version": 1, "count": 2, "data": "OC4XnHK47vpu1JB9/GhfFt6lD3UGgDMG0LhrfFj2s+EgJyHwiYOx2BlKF+bEM8/vqSAGPCdli/pCq8OVunl4SQkNuYoed9ANilg=", "header": "UMbyuaIEAf44MgOQEw8uQDkaM3b1o4U9"}	\N
5002	1000000000000001	AAAA	AAAA	Eh24zCVusc4IiI7sR0wRMgjPq/RUZQWq	eyEGjDaDtb0IVuvMnytmcjy90Fh8yEm2G5XGM4+eBa8wDIDbXuCigCKJ+2DN8YimjkbWSXdwT8ZQc8JSeTKU+Yt3f6oaRgnJ8m6fD4zjKTcBrnGuwaItvrsqX5ebF1o3yasIzWqZPCxY7gamNeP/yPAxW7zb8nXVeMkLpZ8=	0	\N	\N	\N
\.
COPY public.collection_files (file_id, collection_id, encrypted_key, key_decryption_nonce, is_deleted, updation_time, c_owner_id, f_owner_id, created_at, action_user, action) FROM stdin;
5001	101	/egfOYaSHfuZL8F70ww9N1gH/Mprcl+ttCvGK9EjB/AGcjGRsTg1FkWFbUINf+aS	iWWJZYlliWWJZYlliWWJZYlliWWJZYll	f	0	1000000000000001	1000000000000001	0	\N	\N
5001	102	v4Rx5AjS+zVzd/p37eivGaLoTSNecsYlf7gccNpTIsAusfgxAeF4fLmGuOCPLYQe	iWaJZolmiWaJZolmiWaJZolmiWaJZolm	f	0	1000000000000001	1000000000000001	0	\N	\N
5002	101	k2GY29DGp2nVUxQ4Myf33VL+mHwuQ2UfmYuPcWaMXrB9A8Um+DXDhQKzYVb4XTWx	imWKZYplimWKZYplimWKZYplimWKZYpl	f	0	1000000000000001	1000000000000001	0	\N	\N
5002	103	M2FuJcpuRWpwRDwMFcNmVR8lJEl+AlYmomq43eMGHJM9fYG5oiZ4TgHgtmmiU4wV	imeKZ4pnimeKZ4pnimeKZ4pnimeKZ4pn	f	0	1000000000000001	1000000000000001	0	\N	\N
\.
